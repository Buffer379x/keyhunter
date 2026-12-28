use super::*;
use crate::catalog::provider::ProviderStatus;
use std::sync::Mutex;

/// A synthetic Microsoft catalog: the products by id, and what its search leaves out.
#[derive(Default)]
struct Store {
    products: BTreeMap<String, Value>,
    delisted: BTreeSet<String>,
    searches: Mutex<Vec<String>>,
}

#[async_trait::async_trait]
impl CatalogProvider for Store {
    async fn search(&self, _: &str, _: i64) -> Result<Vec<CatalogGame>, CatalogError> {
        Ok(vec![])
    }
    async fn game(&self, _: i64) -> Result<Option<CatalogGame>, CatalogError> {
        Ok(None)
    }
    async fn editions(&self, _: i64) -> Result<Vec<CatalogGame>, CatalogError> {
        Ok(vec![])
    }
    async fn status(&self) -> ProviderStatus {
        ProviderStatus {
            configured: true,
            state: "ready".into(),
            last_success_at: None,
            retry_at: None,
        }
    }
    async fn store_products(
        &self,
        ids: &[String],
        market: &str,
        language: &str,
    ) -> Result<Vec<Value>, CatalogError> {
        assert_eq!(market, "DE");
        Ok(ids
            .iter()
            .filter_map(|id| self.products.get(id).cloned())
            .map(|mut product| {
                if language == "de-de" {
                    let texts = &mut product["LocalizedProperties"][0];
                    let title = texts["ProductTitle"].as_str().unwrap();
                    texts["ProductTitle"] = title.replace("Costume", "Kostüm").into();
                }
                product
            })
            .collect())
    }
    async fn store_titles(
        &self,
        text: &str,
        _: &str,
    ) -> Result<Vec<(String, String, String)>, CatalogError> {
        self.searches.lock().unwrap().push(text.to_owned());
        let key = match_key(text);
        Ok(self
            .products
            .iter()
            .filter(|(id, _)| !self.delisted.contains(*id))
            .map(|(id, product)| {
                (
                    id.clone(),
                    title(product).unwrap().to_owned(),
                    product["ProductType"].as_str().unwrap().to_owned(),
                )
            })
            .filter(|(_, title, _)| match_key(title).starts_with(&key))
            .collect())
    }
}

/// "GAME" → "GAME00000000", a valid store id.
fn sid(short: &str) -> String {
    format!("{short:0<12}")
}

impl Store {
    fn add(&mut self, id: &str, kind: &str, title: &str, cents: Option<i64>, contents: &[&str]) {
        let id = sid(id);
        let bundled: Vec<Value> = contents.iter().map(|c| json!({"BigId":sid(c)})).collect();
        let availabilities: Vec<Value> = cents
            .iter()
            .map(|cents| {
                json!({"Actions":["Details","Purchase"],"Conditions":{},
                "OrderManagementData":{"Price":{"ListPrice":*cents as f64 / 100.0,"MSRP":*cents as f64 / 100.0,"CurrencyCode":"EUR"}}})
            })
            .collect();
        self.products.insert(
            id.clone(),
            json!({"ProductId":id,"ProductType":kind,
            "Properties":{"XboxConsoleGenCompatible":["ConsoleGen8","ConsoleGen9"]},
            "LocalizedProperties":[{"ProductTitle":title,"ShortDescription":""}],
            "MarketProperties":[{"RelatedProducts":[]}],
            "DisplaySkuAvailabilities":[{"Sku":{"SkuId":"0010","SkuType":"full",
                "Properties":{"IsTrial":false,"IsBundle":!contents.is_empty(),"BundledSkus":bundled}},
                "Availabilities":availabilities}]}),
        );
    }

    /// `id` names `bundle` as a bundle it is part of, like the catalog does also for bundles no longer sold.
    fn relate(&mut self, id: &str, bundle: &str) {
        self.products.get_mut(&sid(id)).unwrap()["MarketProperties"][0]["RelatedProducts"]
            .as_array_mut()
            .unwrap()
            .push(json!({"RelatedProductId":sid(bundle),"RelationshipType":"Bundle"}));
    }

    /// An edition like "Kakarot Legendary": the game, two season passes with add-ons, one of them in a small pack too,
    /// and a costume nobody sells by itself. The store no longer lists the edition.
    fn legendary() -> Self {
        let mut store = Self::default();
        store.add("GAME", "Game", "Star Saga", Some(1399), &[]);
        store.add(
            "EDITION",
            "Game",
            "Star Saga Legendary Edition",
            None,
            &["GAME", "PASS1", "PASS2", "COSTUME", "EPI1"],
        );
        store.add(
            "PASS1",
            "Durable",
            "STAR SAGA Season Pass",
            Some(1249),
            &["EPI1", "EPI2", "TRUNK"],
        );
        store.add(
            "PASS2",
            "Durable",
            "STAR SAGA Season Pass 2",
            Some(3999),
            &["EPI3", "EPI4"],
        );
        store.add(
            "EPI1",
            "Durable",
            "STAR SAGA - New Power Episode 1",
            None,
            &[],
        );
        store.add(
            "EPI2",
            "Durable",
            "STAR SAGA - New Power Episode 2",
            None,
            &[],
        );
        store.add(
            "TRUNK",
            "Durable",
            "STAR SAGA - Trunk Story",
            Some(1999),
            &[],
        );
        store.add("EPI3", "Durable", "STAR SAGA - Tournament", Some(1399), &[]);
        store.add(
            "EPI4",
            "Durable",
            "STAR SAGA - Multiplayer Arena",
            Some(1399),
            &[],
        );
        store.add("COSTUME", "Durable", "Hero Costume", None, &[]);
        store.add(
            "SET",
            "Durable",
            "STAR SAGA - New Power Set",
            Some(999),
            &["EPI1", "EPI2"],
        );
        store.relate("GAME", "EDITION");
        for id in ["EPI1", "EPI2"] {
            store.relate(id, "SET");
        }
        store.delisted.insert(sid("EDITION"));
        store
    }
}

fn wanted(name: &str, base: Option<&str>) -> Wanted {
    Wanted {
        names: vec![name.into()],
        base: base.map(Into::into),
        platform: 169,
        ids: vec![],
    }
}

fn part<'a>(parts: &'a [Part], id: &str) -> &'a Part {
    parts.iter().find(|part| part.id == sid(id)).unwrap()
}

/// The edition is found through the game although the store no longer lists it, every content lies below its deepest
/// pack, and the small pack the store sells joins the tree above the two episodes.
#[tokio::test]
async fn an_edition_is_read_as_a_tree_of_its_contents() {
    let store = Store::legendary();
    let found = read(&store, "DE", &wanted("Star Saga: Legendary Edition", None))
        .await
        .unwrap();
    let Found::Parts { id, title, parts } = found else {
        panic!("{found:?}")
    };
    assert_eq!(
        (id, title.as_str()),
        (sid("EDITION"), "Star Saga Legendary Edition")
    );
    let tree: BTreeMap<&str, Option<&str>> = parts
        .iter()
        .map(|part| {
            (
                part.id.trim_end_matches('0'),
                part.parent.as_deref().map(|id| id.trim_end_matches('0')),
            )
        })
        .collect();
    assert_eq!(
        tree,
        BTreeMap::from([
            ("GAME", None),
            ("PASS1", None),
            ("PASS2", None),
            ("COSTUME", None),
            ("SET", Some("PASS1")),
            ("EPI1", Some("SET")),
            ("EPI2", Some("SET")),
            ("TRUNK", Some("PASS1")),
            ("EPI3", Some("PASS2")),
            ("EPI4", Some("PASS2")),
        ])
    );
    assert_eq!(parts[0].id, sid("GAME"), "the game comes first");
    assert!(parts[0].game && parts[0].sold);
    assert_eq!(parts[0].title, "Star Saga");
    let costume = part(&parts, "COSTUME");
    assert_eq!(
        (costume.name.as_str(), costume.german.as_str(), costume.sold),
        ("Hero Costume", "Hero Kostüm", false)
    );
    assert_eq!(costume.hint.as_deref(), Some("cosmetic"));
    assert_eq!(part(&parts, "PASS1").title, "Season Pass");
    assert_eq!(part(&parts, "PASS1").hint, None, "a pack has no hint");
    assert_eq!(
        part(&parts, "EPI4").hint.as_deref(),
        Some("multiplayer"),
        "named so the owner can set it aside"
    );
}

#[tokio::test]
async fn editions_without_readable_contents_are_told_apart() {
    let mut store = Store::legendary();
    let read = async |store: &Store, name: &str| {
        read(store, "DE", &wanted(name, Some("Star Saga")))
            .await
            .unwrap()
    };
    assert_eq!(
        read(&store, "Star Saga Platinum Edition").await,
        Found::Nothing
    );
    assert!(store.searches.lock().unwrap().len() <= 8, "bounded search");
    let single = read(&store, "Star Saga").await;
    assert!(matches!(single, Found::Single { .. }), "{single:?}");
    // Two variants that hold different things.
    let edition = store.products.get_mut(&sid("EDITION")).unwrap();
    let mut variant = edition["DisplaySkuAvailabilities"][0].clone();
    variant["Sku"]["Properties"]["BundledSkus"] = json!([{"BigId":sid("GAME")}]);
    edition["DisplaySkuAvailabilities"]
        .as_array_mut()
        .unwrap()
        .push(variant);
    assert!(matches!(
        read(&store, "Star Saga Legendary Edition").await,
        Found::Unclear { .. }
    ));
    // A content the catalog does not answer must not silently miss in the comparison.
    let mut store = Store::legendary();
    store.products.remove(&sid("EPI3"));
    assert!(matches!(
        read(&store, "Star Saga Legendary Edition").await,
        Found::Unclear { .. }
    ));
}

/// The link of the owner decides, whatever the title; the id linked by the catalog only with a fitting title.
#[tokio::test]
async fn a_given_store_product_is_taken_only_when_it_is_sure() {
    let store = Store::legendary();
    let mut wish = wanted("Some other name", None);
    wish.ids = vec![(sid("PASS1"), true)];
    let Found::Parts { id, .. } = read(&store, "DE", &wish).await.unwrap() else {
        panic!()
    };
    assert_eq!(id, sid("PASS1"));
    wish.ids = vec![(sid("PASS1"), false)];
    assert_eq!(read(&store, "DE", &wish).await.unwrap(), Found::Nothing);
}

/// A bundle that lists itself or a pack above it must not loop.
#[tokio::test]
async fn contents_that_name_each_other_end() {
    let mut store = Store::default();
    store.add("GAME", "Game", "Loop", Some(999), &[]);
    store.add(
        "EDITION",
        "Game",
        "Loop Gold",
        Some(1999),
        &["GAME", "PASSA"],
    );
    store.add(
        "PASSA",
        "Durable",
        "Loop Pass A",
        Some(999),
        &["PASSB", "EDITION"],
    );
    store.add(
        "PASSB",
        "Durable",
        "Loop Pass B",
        Some(999),
        &["PASSA", "PASSB", "ADDON"],
    );
    store.add("ADDON", "Durable", "Loop Add-on", Some(199), &[]);
    let found = read(&store, "DE", &wanted("Loop Gold", None))
        .await
        .unwrap();
    let Found::Parts { parts, .. } = found else {
        panic!("{found:?}")
    };
    assert_eq!(part(&parts, "ADDON").parent, Some(sid("PASSB")));
    assert_eq!(part(&parts, "PASSB").parent, Some(sid("PASSA")));
    assert_eq!(part(&parts, "PASSA").parent, None);
}

#[test]
fn a_part_carries_the_names_the_shops_use() {
    let mut part = Part {
        id: sid("ADDON"),
        parent: None,
        title: "Phantom".into(),
        name: "Phantom".into(),
        german: "Phantom".into(),
        text: None,
        game: false,
        hint: None,
        sold: true,
        released: Some(1_700_000_000),
        platforms: vec![169],
    };
    let game = as_game(&part, "Neon City", 49, None, 0);
    assert_eq!((game.igdb_id, game.kind.as_str()), (0, "dlc"));
    assert_eq!(
        game.aliases,
        ["Neon City Phantom", "Neon City Phantom DLC", "Phantom DLC"]
    );
    // The console of the wish counts too.
    let ids: Vec<i64> = game.platforms.iter().map(|p| p.id).collect();
    assert_eq!(ids, [169, 49]);
    part.game = true;
    part.name = "Neon City - Standard Edition".into();
    part.german = part.name.clone();
    let game = as_game(&part, "Neon City", 169, Some(5), 0);
    assert_eq!(game.kind, "base_game");
    assert_eq!(game.aliases, ["Neon City"]);
    assert_eq!(game.first_release_date, Some(5));
}

#[test]
fn hints_name_what_a_content_probably_is() {
    let durable = json!({"ProductType":"Durable"});
    for (text, expected) in [
        ("Original Soundtrack", Some("music")),
        ("Mehrspieler-Paket", Some("multiplayer")),
        ("Ritter-Kostüm", Some("cosmetic")),
        ("Neue Episode der Geschichte", Some("story")),
        ("Zwei Gegenstände", Some("bonus")),
        ("Blaue Schüssel", None),
    ] {
        assert_eq!(hint(&durable, text), expected, "{text}");
    }
    assert_eq!(
        hint(&json!({"ProductType":"UnmanagedConsumable"}), "Münzen"),
        Some("currency")
    );
}

#[test]
fn store_links_of_every_kind_carry_the_id() {
    for link in [
        "https://www.xbox.com/de-DE/games/store/star-saga-legendary-edition/9NMQ4H43DJPH",
        "https://www.xbox.com/de-de/games/store/star-saga/9nmq4h43djph/0010?cid=x",
        "https://www.microsoft.com/de-de/p/star-saga/9nmq4h43djph",
        "https://apps.microsoft.com/detail/9nmq4h43djph?hl=de-DE",
    ] {
        assert_eq!(store_id(link).as_deref(), Some("9NMQ4H43DJPH"), "{link}");
    }
    for link in [
        "http://www.xbox.com/de-DE/games/store/x/9NMQ4H43DJPH",
        "https://www.xbox.com.example.org/games/store/x/9NMQ4H43DJPH",
        "https://www.xbox.com/de-DE/games/all-games",
        "9NMQ4H43DJPH",
    ] {
        assert_eq!(store_id(link), None, "{link}");
    }
}

#[test]
fn long_descriptions_end_at_a_word() {
    let product = json!({"LocalizedProperties":[{"ShortDescription":" ","ProductDescription":"Wörter ".repeat(60)}]});
    let text = description(&product).unwrap();
    assert!(text.ends_with("Wörter …") && text.chars().count() <= 162);
    assert_eq!(description(&json!({})), None);
}
