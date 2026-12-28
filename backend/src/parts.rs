//! "Einzelkauf prüfen" (1.7.0): is an edition cheaper bought part by part? The Microsoft catalog says what the edition
//! consists of, down to the add-ons inside a season pass ([`read`]). Every part becomes a hidden item (`game.part`), so
//! the shops are searched and priced by the same jobs, budgets and rules as for a game, but only when the owner asks
//! ([`crate::jobs::ON_REQUEST`]). The browser finds the cheapest way through the tree, so a content the owner does not
//! need changes the sums at once.

use crate::{
    ApiError, ApiResult, Shared,
    catalog::{
        contents::{bundled_ids, edition_label, title, valid_store_id},
        provider::{CatalogError, CatalogGame, CatalogProvider, Platform},
    },
    eventlog::{self, Area, Level},
    extract::{ApiJson, ApiPath},
    internal, jobs, now,
    offers::{self, Link, Wish},
    pricing::{self, Scope, Verdict},
    random_token,
    shops::{custom::Registry, match_key, match_words, near_names, xbox},
};
use axum::{Json, extract::State, http::StatusCode};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sqlx::{AssertSqlSafe, SqliteConnection, SqlitePool};
use std::collections::{BTreeMap, BTreeSet};

/// Most contents of one edition, containers included; more than that is no edition KeyHunter can show as a table.
const MAX_PARTS: usize = 80;
/// Deepest nesting read (edition → season pass → pack → add-on).
const MAX_DEPTH: usize = 5;
/// Most bundles looked at to find the edition, and to find packs that hold some of its contents.
const MAX_BUNDLES: usize = 60;
/// How long one reading may take before another may start.
const LEASE: i64 = 180;
/// Hidden items of parts at most, a bound against a runaway list.
const MAX_ITEMS: i64 = 2000;

const MISSING: ApiError = ApiError(StatusCode::NOT_FOUND, "Wunschlisteneintrag nicht gefunden.");

/// A content of the edition: a product of the Microsoft catalog. With children it is sold as a pack of them.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Part {
    id: String,
    /// The pack it belongs to; `None` directly in the edition.
    parent: Option<String>,
    /// German title without the name of the game.
    title: String,
    /// English title, the one the shops use, and the German one.
    name: String,
    german: String,
    /// First words of the German description.
    text: Option<String>,
    game: bool,
    /// What the content probably is ([`hint`]).
    hint: Option<String>,
    /// The Xbox Store sells it by itself in the target country.
    sold: bool,
    released: Option<i64>,
    platforms: Vec<i64>,
}

/// What the Microsoft catalog says about an edition.
#[derive(Debug, PartialEq)]
enum Found {
    /// No store product with the title of the wish.
    Nothing,
    /// One product only, nothing to buy one by one.
    Single { id: String, title: String },
    /// Several products under one title that hold different things.
    Unclear { id: String, title: String },
    Parts {
        id: String,
        title: String,
        parts: Vec<Part>,
    },
}

/// What is looked for: the titles the edition may have, the game it belongs to and the console of the wish.
struct Wanted {
    names: Vec<String>,
    base: Option<String>,
    platform: i64,
    /// Store ids known already, the surest first; `true` when the owner or a confirmed store product named it.
    ids: Vec<(String, bool)>,
}

fn id_of(product: &Value) -> Option<&str> {
    product["ProductId"].as_str()
}

fn related<'a>(product: &'a Value, relation: &'a str) -> impl Iterator<Item = String> + 'a {
    product["MarketProperties"]
        .as_array()
        .into_iter()
        .flatten()
        .flat_map(|market| market["RelatedProducts"].as_array().into_iter().flatten())
        .filter(move |entry| entry["RelationshipType"] == relation)
        .filter_map(|entry| entry["RelatedProductId"].as_str())
        .filter(|id| valid_store_id(id))
        .map(str::to_ascii_uppercase)
}

/// The store product of the edition. The store's search leaves out what it no longer sells, but the game itself names
/// every bundle it is part of, so an edition that only exists as a key is found too.
async fn find(
    store: &dyn CatalogProvider,
    market: &str,
    wanted: &Wanted,
) -> Result<Option<Value>, CatalogError> {
    let own: BTreeSet<String> = wanted.names.iter().map(|name| match_key(name)).collect();
    let near: BTreeSet<String> = wanted
        .names
        .iter()
        .flat_map(|name| near_names(name))
        .map(|name| match_key(&name))
        .collect();
    let named = |products: &[(Value, Value)], keys: &BTreeSet<String>| {
        products
            .iter()
            .filter(|(english, german)| {
                english["ProductType"] == "Game"
                    && xbox::platforms(english).contains(&wanted.platform)
                    && [english, german]
                        .iter()
                        .filter_map(|product| title(product))
                        .any(|title| keys.contains(&match_key(title)))
            })
            // Of two products with the title the one on sale, then the one with more in it.
            .max_by_key(|(english, _)| {
                (
                    xbox::sold(english),
                    bundled_ids(english).map_or(0, |ids| ids.len()),
                )
            })
            .map(|(english, _)| english.clone())
    };
    for (id, sure) in &wanted.ids {
        let products = both(store, std::slice::from_ref(id), market).await?;
        if *sure {
            if let Some((product, _)) = products.into_iter().next() {
                return Ok(Some(product));
            }
        } else if let Some(product) = named(&products, &own).or_else(|| named(&products, &near)) {
            return Ok(Some(product));
        }
    }
    let Some(first) = wanted.base.as_ref().or(wanted.names.first()) else {
        return Ok(None);
    };
    let words = wanted
        .names
        .first()
        .map(|name| match_words(name))
        .unwrap_or_default();
    let base = wanted.base.as_ref().map(|name| match_words(name));
    let mut texts = xbox::Texts::new(first);
    while let Some(text) = texts.next() {
        let hits = store.store_titles(&text, market).await?;
        let games: Vec<(&String, Vec<String>)> = hits
            .iter()
            .filter(|(id, _, kind)| kind == "Game" && valid_store_id(id))
            .map(|(id, title, _)| (id, match_words(title)))
            .collect();
        let mut ids: BTreeSet<String> = games
            .iter()
            .filter(|(_, title)| {
                let key = title.concat();
                own.contains(&key) || near.contains(&key)
            })
            .map(|(id, _)| (*id).clone())
            .collect();
        // The game: named by the catalog, or the longest title the edition's own begins with.
        let longest = games
            .iter()
            .filter(|(_, title)| {
                !title.is_empty()
                    && (words.starts_with(title) || base.as_ref().is_some_and(|b| b == title))
            })
            .map(|(_, title)| title.len())
            .max();
        let bases: Vec<String> = games
            .iter()
            .filter(|(_, title)| {
                Some(title.len()) == longest
                    && (words.starts_with(title) || base.as_ref().is_some_and(|b| b == title))
            })
            .map(|(id, _)| (*id).clone())
            .take(5)
            .collect();
        if !bases.is_empty() {
            let games = store.store_products(&bases, market, "en-us").await?;
            ids.extend(
                games
                    .iter()
                    .flat_map(|game| related(game, "Bundle"))
                    .take(MAX_BUNDLES),
            );
        }
        if !ids.is_empty() {
            let ids: Vec<String> = ids.into_iter().collect();
            let products = both(store, &ids, market).await?;
            if let Some(product) = named(&products, &own).or_else(|| named(&products, &near)) {
                return Ok(Some(product));
            }
        }
        texts.learn(hits.iter().map(|(_, title, _)| title.as_str()));
    }
    Ok(None)
}

/// The products in English and German; the German one is missing (null) when the catalog does not answer it.
async fn both(
    store: &dyn CatalogProvider,
    ids: &[String],
    market: &str,
) -> Result<Vec<(Value, Value)>, CatalogError> {
    let english = store.store_products(ids, market, "en-us").await?;
    let mut german: BTreeMap<String, Value> = store
        .store_products(ids, market, "de-de")
        .await?
        .into_iter()
        .filter_map(|product| Some((id_of(&product)?.to_owned(), product)))
        .collect();
    Ok(english
        .into_iter()
        .map(|product| {
            let german = id_of(&product)
                .and_then(|id| german.remove(id))
                .unwrap_or_default();
            (product, german)
        })
        .collect())
}

/// `from` holds `to`, directly or inside a pack.
fn reaches(children: &BTreeMap<String, Vec<String>>, from: &str, to: &str) -> bool {
    from == to
        || children
            .get(from)
            .is_some_and(|ids| ids.iter().any(|id| reaches(children, id, to)))
}

/// The contents of the edition as a tree, every product once: one that lies in the edition and in a pack of it belongs
/// to the pack.
async fn read(
    store: &dyn CatalogProvider,
    market: &str,
    wanted: &Wanted,
) -> Result<Found, CatalogError> {
    let Some(root) = find(store, market, wanted).await? else {
        return Ok(Found::Nothing);
    };
    let (Some(id), Some(name)) = (id_of(&root).map(str::to_owned), title(&root)) else {
        return Ok(Found::Nothing);
    };
    let name = name.to_owned();
    let Some(direct) = bundled_ids(&root) else {
        return Ok(Found::Unclear { id, title: name });
    };
    if direct.iter().all(|content| *content == id) {
        return Ok(Found::Single { id, title: name });
    }
    let mut known: BTreeMap<String, Value> = BTreeMap::from([(id.clone(), root)]);
    let mut children: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let mut level = vec![id.clone()];
    for _ in 0..MAX_DEPTH {
        let mut next = BTreeSet::new();
        for pack in &level {
            let Some(ids) = known.get(pack).and_then(bundled_ids) else {
                continue;
            };
            for content in ids {
                if content == *pack || reaches(&children, &content, pack) {
                    continue;
                }
                if !known.contains_key(&content) {
                    next.insert(content.clone());
                }
                children.entry(pack.clone()).or_default().push(content);
            }
        }
        if next.is_empty() {
            break;
        }
        if known.len() + next.len() > MAX_PARTS {
            return Ok(Found::Unclear { id, title: name });
        }
        level = next.into_iter().collect();
        for product in store.store_products(&level, market, "en-us").await? {
            if let Some(content) = id_of(&product) {
                known.insert(content.to_owned(), product);
            }
        }
        // A content the catalog does not know would silently be missing from the comparison.
        if level.iter().any(|content| !known.contains_key(content)) {
            return Ok(Found::Unclear { id, title: name });
        }
    }
    // Every content below its deepest pack.
    let mut depth: BTreeMap<String, usize> = BTreeMap::from([(id.clone(), 0)]);
    let mut parent: BTreeMap<String, String> = BTreeMap::new();
    for _ in 0..=MAX_DEPTH {
        for (pack, contents) in &children {
            let Some(at) = depth.get(pack).copied() else {
                continue;
            };
            for content in contents {
                if depth.get(content).is_none_or(|known| *known <= at) {
                    depth.insert(content.clone(), at + 1);
                    parent.insert(content.clone(), pack.clone());
                }
            }
        }
    }
    packs(store, market, &id, &mut known, &mut parent).await?;

    let ids: Vec<String> = parent.keys().cloned().collect();
    let mut german: BTreeMap<String, Value> = store
        .store_products(&ids, market, "de-de")
        .await?
        .into_iter()
        .filter_map(|product| Some((id_of(&product)?.to_owned(), product)))
        .collect();
    let base = ids
        .iter()
        .filter_map(|content| known.get(content))
        .filter(|product| product["ProductType"] == "Game")
        .filter_map(title)
        .min_by_key(|title| title.chars().count())
        .map(|title| plain_game(title).to_owned())
        .or_else(|| wanted.base.clone())
        .unwrap_or_default();
    let holds: BTreeSet<&String> = parent.values().collect();
    let mut parts: Vec<Part> = ids
        .iter()
        .filter_map(|content| {
            let product = known.get(content)?;
            let translated = german.remove(content).unwrap_or_default();
            let name = title(product)?.trim().to_owned();
            let german = title(&translated).unwrap_or(&name).trim().to_owned();
            let text = description(&translated).or_else(|| description(product));
            let game = product["ProductType"] == "Game";
            Some(Part {
                id: content.clone(),
                parent: parent.get(content).filter(|pack| **pack != id).cloned(),
                title: if game {
                    german.clone()
                } else {
                    edition_label(&german, &base)
                },
                hint: (!game && !holds.contains(content))
                    .then(|| {
                        hint(
                            product,
                            &format!("{name} {}", text.as_deref().unwrap_or_default()),
                        )
                    })
                    .flatten()
                    .map(str::to_owned),
                name,
                german,
                text,
                game,
                sold: xbox::sold(product),
                released: product["MarketProperties"][0]["OriginalReleaseDate"]
                    .as_str()
                    .and_then(|_| {
                        xbox::time_of(&product["MarketProperties"][0]["OriginalReleaseDate"])
                    }),
                platforms: xbox::platforms(product),
            })
        })
        .collect();
    // The game first, then packs, then what is sold by itself, then the rest.
    parts.sort_by_key(|part| {
        (
            !part.game,
            !holds.contains(&part.id),
            !part.sold,
            part.title.to_lowercase(),
        )
    });
    if parts
        .iter()
        .filter(|part| !holds.contains(&part.id))
        .count()
        < 2
    {
        return Ok(Found::Single { id, title: name });
    }
    Ok(Found::Parts {
        id,
        title: name,
        parts,
    })
}

/// Packs the store sells that hold some contents of the edition without being part of it ("A New Power Awakens Set" for
/// the two episodes inside the season pass): another way to buy them, so they join the tree above those contents.
async fn packs(
    store: &dyn CatalogProvider,
    market: &str,
    edition: &str,
    known: &mut BTreeMap<String, Value>,
    parent: &mut BTreeMap<String, String>,
) -> Result<(), CatalogError> {
    let ids: Vec<String> = known
        .values()
        .filter(|product| product["ProductType"] != "Game")
        .flat_map(|product| related(product, "Bundle"))
        .filter(|id| id != edition && !known.contains_key(id))
        .collect::<BTreeSet<_>>()
        .into_iter()
        .take(MAX_BUNDLES)
        .collect();
    if ids.is_empty() {
        return Ok(());
    }
    let mut found: Vec<(String, Vec<String>, Value)> = store
        .store_products(&ids, market, "en-us")
        .await?
        .into_iter()
        .filter(|product| product["ProductType"] != "Game" && xbox::sold(product))
        .filter_map(|product| {
            let contents: Vec<String> = bundled_ids(&product)?
                .into_iter()
                .filter(|content| parent.contains_key(content))
                .collect();
            Some((id_of(&product)?.to_owned(), contents, product))
        })
        .collect();
    found.sort_by(|a, b| b.1.len().cmp(&a.1.len()).then_with(|| a.0.cmp(&b.0)));
    for (id, contents, product) in found {
        let Some(above) = contents
            .first()
            .and_then(|content| parent.get(content))
            .cloned()
        else {
            continue;
        };
        let beside = parent.values().filter(|pack| **pack == above).count();
        // A pack across two others has no place in the tree; one with everything of its pack or with a single content
        // sold by itself says nothing new.
        if contents.iter().any(|content| parent[content] != above)
            || (above != edition && contents.len() == beside)
            || (contents.len() == 1 && xbox::sold(&known[&contents[0]]))
            || known.len() >= MAX_PARTS
        {
            continue;
        }
        for content in contents {
            parent.insert(content, id.clone());
        }
        parent.insert(id.clone(), above);
        known.insert(id, product);
    }
    Ok(())
}

/// The name of the game without the "Standard Edition" some store titles carry.
fn plain_game(title: &str) -> &str {
    let lower = title.to_ascii_lowercase();
    ["standard edition", "standard-edition"]
        .iter()
        .find_map(|end| lower.strip_suffix(end))
        .map_or(title, |rest| {
            title[..rest.len()].trim_end_matches(|c: char| !c.is_alphanumeric() && c != ')')
        })
}

fn description(product: &Value) -> Option<String> {
    let texts = &product["LocalizedProperties"][0];
    let text = [&texts["ShortDescription"], &texts["ProductDescription"]]
        .into_iter()
        .filter_map(Value::as_str)
        .map(|text| text.split_whitespace().collect::<Vec<_>>().join(" "))
        .find(|text| !text.is_empty())?;
    if text.chars().count() <= 160 {
        return Some(text);
    }
    let cut: String = text.chars().take(160).collect();
    let end = cut.rfind(' ').unwrap_or(cut.len());
    Some(format!("{} …", cut[..end].trim_end()))
}

/// What a content probably is, from its type and the words of its title and description. The catalog has no such field,
/// so the page says "vermutlich".
fn hint(product: &Value, text: &str) -> Option<&'static str> {
    if product["ProductType"]
        .as_str()
        .is_some_and(|kind| kind.contains("Consumable"))
    {
        return Some("currency");
    }
    let text = text.to_lowercase();
    let has = |words: &[&str]| words.iter().any(|word| text.contains(word));
    if has(&["soundtrack", "artbook", "art book", "musik", "music"]) {
        Some("music")
    } else if has(&["multiplayer", "mehrspieler", "pvp", "koop", "co-op"]) {
        Some("multiplayer")
    } else if has(&[
        "kostüm",
        "costume",
        "skin",
        "outfit",
        "kosmetisch",
        "cosmetic",
        "emote",
        "lackierung",
        "livery",
    ]) {
        Some("cosmetic")
    } else if has(&[
        "story",
        "handlung",
        "episode",
        "kampagne",
        "campaign",
        "mission",
        "quest",
        "kapitel",
        "erweiterung",
        "expansion",
    ]) {
        Some("story")
    } else if has(&[
        "gegenstand",
        "gegenstände",
        "item",
        "boost",
        "werte",
        "währung",
        "bonus",
        "waffe",
        "weapon",
    ]) {
        Some("bonus")
    } else {
        None
    }
}

/// The part as the catalog game its hidden item is matched with ([`Wish::part`]).
fn as_game(part: &Part, game: &str, platform: i64, released: Option<i64>, at: i64) -> CatalogGame {
    let mut aliases = vec![part.german.clone()];
    // "Phantom Liberty" in the store is "Cyberpunk 2077: Phantom Liberty" in the shops.
    let words = match_words(game);
    for title in [&part.name, &part.german] {
        if part.game {
            aliases.push(plain_game(title).to_owned());
        } else if !words.is_empty() && !match_words(title).starts_with(&words) {
            aliases.push(format!("{game} {title}"));
        }
    }
    if !part.game {
        let named: Vec<String> = std::iter::once(&part.name)
            .chain(&aliases)
            .map(|name| format!("{name} DLC"))
            .collect();
        aliases.extend(named);
    }
    aliases.retain(|alias| *alias != part.name);
    aliases.sort();
    aliases.dedup();
    let mut platforms = part.platforms.clone();
    if !platforms.contains(&platform) {
        platforms.push(platform);
    }
    CatalogGame {
        igdb_id: 0,
        name: part.name.clone(),
        slug: None,
        summary: None,
        first_release_date: released.or(part.released),
        platforms: platforms
            .into_iter()
            .map(|id| Platform {
                id,
                name: String::new(),
            })
            .collect(),
        aliases,
        cover_url: None,
        artwork_url: None,
        store_product_id: Some(part.id.clone()),
        version_parent: None,
        edition_name: None,
        kind: if part.game { "base_game" } else { "dlc" }.into(),
        fetched_at: at,
        info: None,
    }
}

/// The hidden item of a part, new or updated.
async fn item(
    conn: &mut SqliteConnection,
    part: &Part,
    game: &CatalogGame,
    platform: i64,
    t: i64,
) -> ApiResult<String> {
    let token = || Ok::<_, ApiError>(random_token().map_err(|_| internal())?[..32].to_string());
    // Letters and a colon: no manual title has such a key.
    let key = format!("store:{}:{platform}", part.id);
    let game_id: String = sqlx::query_scalar(
        "INSERT INTO game(id,manual_title,manual_key,created_at,part) VALUES(?,?,?,?,?)
        ON CONFLICT(manual_key) DO UPDATE SET manual_title=excluded.manual_title,part=excluded.part RETURNING id",
    )
    .bind(token()?)
    .bind(&part.name)
    .bind(key)
    .bind(t)
    .bind(serde_json::to_string(game).map_err(|_| internal())?)
    .fetch_one(&mut *conn)
    .await?;
    Ok(sqlx::query_scalar(
        "INSERT INTO wishlist_item(id,game_id,platform_id,created_at,state,viewed_at) VALUES(?,?,?,?,'preview',?)
        ON CONFLICT(game_id,platform_id) DO UPDATE SET viewed_at=excluded.viewed_at RETURNING id",
    )
    .bind(token()?)
    .bind(game_id)
    .bind(platform)
    .bind(t)
    .bind(t)
    .fetch_one(&mut *conn)
    .await?)
}

/// Removes the hidden items no check holds any more, with their prices and jobs.
async fn sweep(conn: &mut SqliteConnection) -> sqlx::Result<()> {
    sqlx::query("DELETE FROM wishlist_item WHERE state='preview' AND game_id IN (SELECT id FROM game WHERE part IS NOT NULL)
        AND id NOT IN (SELECT item_id FROM part_item)")
        .execute(&mut *conn)
        .await?;
    sqlx::query(
        "DELETE FROM game WHERE part IS NOT NULL AND id NOT IN (SELECT game_id FROM wishlist_item)",
    )
    .execute(&mut *conn)
    .await?;
    Ok(())
}

/// The game was bought or removed: its check and the parts only it needs go.
pub(crate) async fn forget(conn: &mut SqliteConnection, wish: &str) -> sqlx::Result<()> {
    let known = sqlx::query("DELETE FROM part_check WHERE wish_id=?")
        .bind(wish)
        .execute(&mut *conn)
        .await?
        .rows_affected();
    if known > 0 {
        sweep(conn).await?;
    }
    Ok(())
}

/// Stores what was read and asks the shops for every part, ahead of all other checks.
async fn store(
    state: &Shared,
    wish: &str,
    platform: i64,
    released: Option<i64>,
    found: Found,
) -> ApiResult<()> {
    let t = now();
    let (status, id, title, parts) = match found {
        Found::Nothing => ("not_found", None, None, vec![]),
        Found::Single { id, title } => ("single", Some(id), Some(title), vec![]),
        Found::Unclear { id, title } => ("unclear", Some(id), Some(title), vec![]),
        Found::Parts { id, title, parts } => ("ready", Some(id), Some(title), parts),
    };
    let game = parts
        .iter()
        .find(|part| part.game)
        .map(|part| plain_game(&part.name).to_owned())
        .unwrap_or_default();
    let mut tx = state.pool.begin_with("BEGIN IMMEDIATE").await?;
    let changed = sqlx::query(
        "UPDATE part_check SET status=?,product_id=COALESCE(?,CASE WHEN chosen THEN product_id END),title=?,tree=?,checked_at=?,lease_until=0
        WHERE wish_id=? AND EXISTS(SELECT 1 FROM wishlist_item WHERE id=wish_id AND state='wished')",
    )
    .bind(status)
    .bind(id)
    .bind(title)
    .bind(serde_json::to_string(&parts).map_err(|_| internal())?)
    .bind(t)
    .bind(wish)
    .execute(&mut *tx)
    .await?
    .rows_affected();
    if changed == 0 {
        // Removed or bought while the catalog answered.
        return Ok(());
    }
    sqlx::query("DELETE FROM part_item WHERE wish_id=?")
        .bind(wish)
        .execute(&mut *tx)
        .await?;
    let mut items = vec![wish.to_owned()];
    for part in &parts {
        // The year of the catalog tells two games of one name apart; the store's own date may be that of a re-release.
        let year = released.filter(|_| part.game);
        let entry = as_game(part, &game, platform, year, t);
        let item = item(&mut tx, part, &entry, platform, t).await?;
        sqlx::query("INSERT INTO part_item(wish_id,product_id,item_id) VALUES(?,?,?)")
            .bind(wish)
            .bind(&part.id)
            .bind(&item)
            .execute(&mut *tx)
            .await?;
        if part.sold {
            // The store product is known, no search is needed.
            let url = xbox::link(&part.id);
            sqlx::query("INSERT INTO offer_link(wish_id,source,url,auto_discovered) VALUES(?,'xbox',?,1) ON CONFLICT(wish_id,source,url) DO NOTHING")
                .bind(&item)
                .bind(&url)
                .execute(&mut *tx)
                .await?;
            sqlx::query("INSERT OR IGNORE INTO shop_job(source,link_id,due) SELECT source,id,? FROM offer_link WHERE wish_id=? AND source='xbox' AND url=?")
                .bind(t)
                .bind(&item)
                .bind(&url)
                .execute(&mut *tx)
                .await?;
        }
        if part.sold
            || part.game
            || parts
                .iter()
                .any(|other| other.parent.as_ref() == Some(&part.id))
        {
            // A game or a pack may outlive its sale in the store as a key. A single add-on the store does not sell is only
            // looked up in the index of the shops, not searched for.
            sqlx::query("INSERT OR IGNORE INTO shop_job(source,wish_id,due) SELECT s.id,?,? FROM source_settings s LEFT JOIN custom_shop c ON c.id=s.id
                WHERE s.id='eneba' OR c.mode='server' AND c.discovery='search'")
                .bind(&item)
                .bind(t)
                .execute(&mut *tx)
                .await?;
        }
        items.push(item);
    }
    sweep(&mut tx).await?;
    tx.commit().await?;
    if status == "ready" {
        jobs::attach::attach_candidates(&state.pool, &items, true).await;
        offers::request_checks(&state.pool, &items, t).await?;
    }
    Ok(())
}

/// Reads the edition of the wish and stores the result; runs on its own, the page follows with [`get`].
async fn run(state: &Shared, wish: &str) -> ApiResult<()> {
    let item = crate::wishlist::item(&state.pool, wish).await?;
    let names = offers::wish(&state.pool, wish).await?.names();
    let market = offers::target(&state.pool).await?;
    let (chosen, known): (Option<String>, Option<String>) = sqlx::query_as(
        "SELECT (SELECT product_id FROM part_check WHERE wish_id=?1 AND chosen),
        (SELECT url FROM offer_link WHERE wish_id=?1 AND source='xbox' AND review='confirmed' ORDER BY id LIMIT 1)",
    )
    .bind(wish)
    .fetch_one(&state.pool)
    .await?;
    let game = item.game.as_ref();
    let parent: Option<CatalogGame> = match game.and_then(|game| game.version_parent) {
        Some(id) => {
            sqlx::query_scalar::<_, String>("SELECT payload FROM catalog_game WHERE igdb_id=?")
                .bind(id)
                .fetch_optional(&state.pool)
                .await?
                .and_then(|raw| serde_json::from_str(&raw).ok())
        }
        None => None,
    };
    let base = parent.as_ref().map(|game| game.name.clone());
    let mut all = names;
    if let (Some(base), Some(edition)) = (&base, game.and_then(|game| game.edition_name.as_ref())) {
        all.push(format!("{base} {edition}"));
    }
    let sure = chosen
        .or_else(|| known.and_then(|url| crate::catalog::contents::store_id(&url)))
        .map(|id| (id, true));
    let linked = game
        .and_then(|game| game.store_product_id.clone())
        .map(|id| (id, false));
    let wanted = Wanted {
        names: all,
        base,
        platform: item.platform_id,
        ids: sure.into_iter().chain(linked).collect(),
    };
    match read(state.catalog.as_ref(), &market, &wanted).await {
        Ok(found) => {
            let released = parent.and_then(|game| game.first_release_date);
            store(state, wish, item.platform_id, released, found).await
        }
        Err(error) => {
            tracing::warn!(?error, "Contents of an edition could not be read");
            let game = eventlog::game(&state.pool, wish).await;
            eventlog::record_once(
                &state.pool,
                Level::Warn,
                Area::Fetch,
                format!("Inhalte von {game} konnten bei Microsoft nicht gelesen werden"),
                eventlog::REPEAT,
            )
            .await;
            // What an earlier check read stays.
            sqlx::query("UPDATE part_check SET status='unavailable',lease_until=0 WHERE wish_id=?")
                .bind(wish)
                .execute(&state.pool)
                .await?;
            Ok(())
        }
    }
}

async fn wished(pool: &SqlitePool, id: &str) -> ApiResult<i64> {
    sqlx::query_scalar("SELECT platform_id FROM wishlist_item WHERE id=? AND state='wished'")
        .bind(id)
        .fetch_optional(pool)
        .await?
        .ok_or(MISSING)
}

#[derive(Deserialize)]
pub(crate) struct CheckInput {
    /// Xbox Store page of the edition, when KeyHunter did not find it or took the wrong one.
    url: Option<String>,
}

/// POST /api/v1/wishlist/{id}/parts ("Einzelkauf prüfen"): reads the edition in the background.
pub(crate) async fn check(
    State(state): State<Shared>,
    ApiPath(id): ApiPath<String>,
    ApiJson(input): ApiJson<CheckInput>,
) -> ApiResult<(StatusCode, Json<Value>)> {
    let platform = wished(&state.pool, &id).await?;
    if !matches!(platform, 169 | 49) {
        return Err(ApiError(
            StatusCode::CONFLICT,
            "Der Einzelkauf lässt sich nur für Xbox One und Xbox Series X|S prüfen.",
        ));
    }
    if offers::target(&state.pool).await?.is_empty() {
        return Err(ApiError(
            StatusCode::CONFLICT,
            "Wähle zuerst in den Einstellungen dein Zielland.",
        ));
    }
    let chosen = match input
        .url
        .as_deref()
        .map(str::trim)
        .filter(|url| !url.is_empty())
    {
        Some(url) => Some(store_id(url).ok_or(ApiError(
            StatusCode::BAD_REQUEST,
            "Gib den Link zur Seite der Edition im Xbox Store ein.",
        ))?),
        None => None,
    };
    let count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM game WHERE part IS NOT NULL")
        .fetch_one(&state.pool)
        .await?;
    if count >= MAX_ITEMS {
        return Err(ApiError(
            StatusCode::CONFLICT,
            "Es sind schon zu viele Editionen geprüft. Entferne zuerst ein Spiel von der Wunschliste.",
        ));
    }
    let t = now();
    let claimed = sqlx::query(
        "INSERT INTO part_check(wish_id,status,product_id,chosen,lease_until) VALUES(?1,'reading',?2,?2 IS NOT NULL,?3)
        ON CONFLICT(wish_id) DO UPDATE SET status='reading',lease_until=excluded.lease_until,
            product_id=COALESCE(excluded.product_id,product_id),chosen=MAX(chosen,excluded.chosen)
        WHERE part_check.lease_until<=?4",
    )
    .bind(&id)
    .bind(chosen)
    .bind(t + LEASE)
    .bind(t)
    .execute(&state.pool)
    .await?
    .rows_affected();
    if claimed > 0 {
        let game = eventlog::game(&state.pool, &id).await;
        eventlog::record(
            &state.pool,
            Level::Info,
            Area::Offers,
            format!("Einzelkauf für {game} wird geprüft"),
        )
        .await;
        let (state, id) = (state.clone(), id.clone());
        tokio::spawn(async move {
            if let Err(error) = run(&state, &id).await {
                tracing::warn!(reason = error.1, "Check of the parts incomplete");
                let _ = sqlx::query(
                    "UPDATE part_check SET status='unavailable',lease_until=0 WHERE wish_id=?",
                )
                .bind(&id)
                .execute(&state.pool)
                .await;
            }
        });
    }
    Ok((StatusCode::ACCEPTED, Json(view(&state, &id).await?)))
}

/// The store id in a link the owner pasted: any language, with or without the title and the SKU behind the id.
fn store_id(raw: &str) -> Option<String> {
    let url = url::Url::parse(raw).ok()?;
    let host = url.host_str()?;
    (url.scheme() == "https"
        && [
            "xbox.com",
            "www.xbox.com",
            "microsoft.com",
            "www.microsoft.com",
            "apps.microsoft.com",
        ]
        .contains(&host))
    .then(|| {
        url.path_segments()?
            .rev()
            .find(|part| valid_store_id(part) && part.bytes().any(|c| c.is_ascii_digit()))
            .map(str::to_ascii_uppercase)
    })?
}

#[derive(Deserialize)]
pub(crate) struct SkipInput {
    ids: Vec<String>,
}

/// PUT /api/v1/wishlist/{id}/parts/skipped: the contents the owner has or does not need.
pub(crate) async fn skip(
    State(state): State<Shared>,
    ApiPath(id): ApiPath<String>,
    ApiJson(input): ApiJson<SkipInput>,
) -> ApiResult<StatusCode> {
    wished(&state.pool, &id).await?;
    if input.ids.len() > MAX_PARTS * 2 || input.ids.iter().any(|id| !valid_store_id(id)) {
        return Err(ApiError(StatusCode::BAD_REQUEST, "Ungültige Auswahl."));
    }
    let mut tx = state.pool.begin_with("BEGIN IMMEDIATE").await?;
    let known: bool = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM part_check WHERE wish_id=?)")
        .bind(&id)
        .fetch_one(&mut *tx)
        .await?;
    if !known {
        return Err(ApiError(
            StatusCode::CONFLICT,
            "Prüfe zuerst den Einzelkauf dieses Spiels.",
        ));
    }
    sqlx::query("DELETE FROM part_skip WHERE wish_id=?")
        .bind(&id)
        .execute(&mut *tx)
        .await?;
    sqlx::query(
        "INSERT OR IGNORE INTO part_skip(wish_id,product_id) SELECT ?,value FROM json_each(?)",
    )
    .bind(&id)
    .bind(serde_json::to_string(&input.ids).map_err(|_| internal())?)
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

/// GET /api/v1/wishlist/{id}/parts
pub(crate) async fn get(
    State(state): State<Shared>,
    ApiPath(id): ApiPath<String>,
) -> ApiResult<Json<Value>> {
    wished(&state.pool, &id).await?;
    Ok(Json(view(&state, &id).await?))
}

/// A price of a part or of the edition.
#[derive(Clone, Debug, PartialEq, Serialize)]
struct Offer {
    cents: i64,
    source: String,
    name: String,
    region: Option<String>,
    url: String,
    observed_at: i64,
    /// Can be bought for the target country, so no VPN is needed.
    home: bool,
}

/// The prices of one item: the best key for the target country, the Xbox Store and the cheapest of any region.
#[derive(Debug, Default, PartialEq, Serialize)]
struct Offers {
    key: Option<Offer>,
    store: Option<Offer>,
    world: Option<Offer>,
    /// Offers in stock that do not match surely enough to count.
    unsure: usize,
}

/// The price of a verdict, also one that is older than a price in the lists may be: the parts are only checked on request,
/// and the page names the time. A discount that ended since counts with the regular price.
fn cents(verdict: &Verdict, product: &crate::shops::Product, t: i64) -> Option<i64> {
    if !(verdict.eligible() || verdict.last_known()) {
        return None;
    }
    product
        .offers
        .iter()
        .filter_map(|quote| match quote.until {
            Some(until) if until <= t => quote.list_cents,
            _ => Some(quote.cents),
        })
        .filter(|cents| pricing::valid_cents(*cents))
        .min()
}

fn offers_of(wish: &Wish, links: &[Link], registry: &Registry, target: &str, t: i64) -> Offers {
    let mut best = Offers::default();
    let scope = Scope::target(target);
    for link in links {
        let Some(product) = link.product() else {
            continue;
        };
        let anywhere = pricing::evaluate(link, wish, Some(&product), &Scope::AllRegions, t);
        let Some(cents) = cents(&anywhere, &product, t) else {
            best.unsure += usize::from(
                link.enabled
                    && link.review == "pending"
                    && !anywhere.has(pricing::Reason::NotAKey)
                    && !anywhere.has(pricing::Reason::SoldOut)
                    && pricing::min_cents(&product).is_some(),
            );
            continue;
        };
        let home = pricing::evaluate(link, wish, Some(&product), &scope, t).fits_target();
        let offer = Offer {
            cents,
            source: link.source.clone(),
            name: registry
                .get(&link.source)
                .map_or_else(|| link.source.clone(), |shop| shop.name().to_owned()),
            region: product.region.clone(),
            url: link.url().to_owned(),
            observed_at: link.observed_at.unwrap_or_default(),
            home,
        };
        let slots = [
            (home && link.source != "xbox", &mut best.key),
            (home && link.source == "xbox", &mut best.store),
            (true, &mut best.world),
        ];
        for (fits, slot) in slots {
            // At the same price the offer that needs no VPN wins.
            if fits
                && slot
                    .as_ref()
                    .is_none_or(|old| (offer.cents, !offer.home) < (old.cents, !old.home))
            {
                *slot = Some(offer.clone());
            }
        }
    }
    best
}

type CheckRow = (
    String,
    Option<String>,
    bool,
    Option<String>,
    Option<String>,
    Option<i64>,
    i64,
);

async fn view(state: &Shared, id: &str) -> ApiResult<Value> {
    let pool = &state.pool;
    let target = offers::target(pool).await?;
    let row: Option<CheckRow> = sqlx::query_as(
        "SELECT status,product_id,chosen,title,tree,checked_at,lease_until FROM part_check WHERE wish_id=?",
    )
    .bind(id)
    .fetch_optional(pool)
    .await?;
    let t = now();
    let Some((status, product, chosen, title, tree, checked_at, lease)) = row else {
        return Ok(
            json!({"status":"none","checked_at":null,"product":null,"pending":0,"resumes_at":null,
            "edition":Offers::default(),"parts":[],"skipped":[],"target_country":target}),
        );
    };
    // A reading the service did not finish (a restart) is over with its lease.
    let status = if status == "reading" && lease <= t {
        "unavailable"
    } else {
        &status
    };
    let parts: Vec<Part> = tree
        .and_then(|raw| serde_json::from_str(&raw).ok())
        .unwrap_or_default();
    let mut items: BTreeMap<String, String> =
        sqlx::query_as("SELECT product_id,item_id FROM part_item WHERE wish_id=?")
            .bind(id)
            .fetch_all(pool)
            .await?
            .into_iter()
            .collect();
    let mut ids: Vec<&str> = items.values().map(String::as_str).collect();
    // The earliest time a shop goes on: later than now when all of them rest (an error, the daily budget).
    let (pending, resumes): (i64, Option<i64>) = sqlx::query_as(AssertSqlSafe(format!(
        "SELECT COUNT(*),MIN(MAX(p.retry_at,CASE WHEN p.budget_day=?2 AND p.jobs_today>=COALESCE(s.daily_jobs,?3) THEN (?2+1)*86400 ELSE 0 END)) FROM {} WHERE j.due<{} AND t.id IN (SELECT value FROM json_each(?1)) AND s.enabled AND s.configured
        AND (j.link_id IS NULL OR l.review!='rejected') AND j.source NOT IN (SELECT id FROM custom_shop WHERE mode='browser')",
        jobs::JOBS,
        jobs::ON_REQUEST
    )))
    .bind(serde_json::to_string(&ids).map_err(|_| internal())?)
    .bind(t / crate::DAY)
    .bind(jobs::budget::daily_budget())
    .fetch_one(pool)
    .await?;
    ids.push(id);
    let ids = serde_json::to_string(&ids).map_err(|_| internal())?;
    let wishes: BTreeMap<String, Wish> = offers::wishes(pool, &ids).await?.into_iter().collect();
    let links = offers::links_of_items(pool, &ids).await?;
    let registry = Registry::load(pool).await?;
    let prices = |item: &str| {
        wishes.get(item).map_or_else(Offers::default, |wish| {
            offers_of(
                wish,
                links.get(item).map_or(&[][..], Vec::as_slice),
                &registry,
                &target,
                t,
            )
        })
    };
    let skipped: Vec<String> =
        sqlx::query_scalar("SELECT product_id FROM part_skip WHERE wish_id=? ORDER BY product_id")
            .bind(id)
            .fetch_all(pool)
            .await?;
    let rows: Vec<Value> = parts
        .iter()
        .map(|part| {
            let item = items.remove(&part.id).unwrap_or_default();
            json!({"id":part.id,"parent":part.parent,"title":part.title,"name":part.german,"text":part.text,
                "game":part.game,"hint":part.hint,"sold":part.sold,"offers":prices(&item)})
        })
        .collect();
    Ok(json!({
        "status":status,
        "checked_at":checked_at,
        "product":product.map(|product| json!({"url":xbox::link(&product),"title":title,"chosen":chosen})),
        "pending":pending,
        "resumes_at":resumes.filter(|at| *at > t),
        "edition":prices(id),
        "parts":rows,
        "skipped":skipped,
        "target_country":target,
    }))
}

#[cfg(test)]
mod tests;
