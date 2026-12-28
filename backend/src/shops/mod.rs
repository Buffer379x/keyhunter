pub(crate) mod custom;
pub(crate) mod custom_api;
mod driffle;
mod eneba;
mod generic;
mod http;
mod titles;
pub(crate) mod xbox;

pub(crate) use titles::{match_key, match_words, near_names, written_alike};

use serde::{Deserialize, Serialize};
use url::Url;

/// Source id of the Xbox Store (1.5.0).
pub(crate) const XBOX: &str = "xbox";

#[derive(Clone, Copy, Debug)]
pub(crate) enum Shop<'a> {
    Eneba,
    Driffle,
    /// The Xbox Store of the target country (1.5.0, [`xbox`]).
    Xbox,
    Custom(&'a custom::CustomShop),
}

impl PartialEq for Shop<'_> {
    fn eq(&self, other: &Self) -> bool {
        self.id() == other.id()
    }
}

impl<'a> Shop<'a> {
    pub(crate) const ALL: [Self; 3] = [Self::Eneba, Self::Driffle, Self::Xbox];

    pub(crate) fn id(self) -> &'a str {
        match self {
            Self::Eneba => "eneba",
            Self::Driffle => "driffle",
            Self::Xbox => "xbox",
            Self::Custom(shop) => &shop.id,
        }
    }

    /// Display name ("Eneba"), for log messages.
    pub(crate) fn name(self) -> &'a str {
        match self {
            Self::Eneba => "Eneba",
            Self::Driffle => "Driffle",
            Self::Xbox => "Xbox Store",
            Self::Custom(shop) => &shop.config.name,
        }
    }

    pub(crate) fn host(self) -> &'a str {
        match self {
            Self::Eneba => "www.eneba.com",
            Self::Driffle => "driffle.com",
            Self::Xbox => xbox::HOST,
            Self::Custom(shop) => &shop.host,
        }
    }

    pub(crate) fn from_id(id: &str) -> Option<Self> {
        match id {
            "eneba" => Some(Self::Eneba),
            "driffle" => Some(Self::Driffle),
            "xbox" => Some(Self::Xbox),
            _ => None,
        }
    }

    pub(crate) fn is_server(self) -> bool {
        !matches!(self, Self::Custom(shop) if shop.config.mode == custom::Mode::Browser)
    }

    pub(crate) fn mode(self) -> Option<custom::Mode> {
        match self {
            Self::Custom(shop) => Some(shop.config.mode),
            _ => None,
        }
    }

    pub(crate) fn product_url(self, raw: &str) -> Option<Url> {
        if let Self::Custom(shop) = self {
            return shop.product_url(raw);
        }
        if let Self::Xbox = self {
            return xbox::product_url(raw);
        }
        let url = Url::parse(raw).ok()?;
        if url.scheme() != "https"
            || url.host_str() != Some(self.host())
            || url.port().is_some()
            || !url.username().is_empty()
            || url.password().is_some()
            || url.query().is_some()
            || url.fragment().is_some()
        {
            return None;
        }
        let path = url
            .path()
            .strip_prefix("/de/")
            .or_else(|| url.path().strip_prefix('/'))?;
        let valid = match self {
            Self::Eneba => path.starts_with("xbox-") && path.contains("-key-"),
            Self::Driffle => {
                path.contains("-xbox-live-digital-")
                    && path.rsplit_once("-p").is_some_and(|(_, id)| {
                        !id.is_empty() && id.len() <= 12 && id.bytes().all(|c| c.is_ascii_digit())
                    })
            }
            Self::Xbox | Self::Custom(_) => unreachable!(),
        };
        if path.len() > 220
            || !valid
            || !path
                .bytes()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'-')
        {
            return None;
        }
        Url::parse(&format!("https://{}/de/{path}", self.host())).ok()
    }

    /// The product behind a link; `country` is the target country, the market of the Xbox Store (the shops ignore it).
    pub(crate) async fn product(self, url: &Url, country: &str) -> Result<Product, ShopError> {
        if let Self::Xbox = self {
            return xbox::product(url, country).await;
        }
        let mut client = http::PublicClient::new(self).await?;
        let limit = if matches!(self, Self::Custom(_)) {
            custom::HTML_LIMIT
        } else {
            2 * 1024 * 1024
        };
        let body = client.get(url, limit, false).await?;
        self.parse(url, &body)
    }

    /// The product of a page body, without any request.
    pub(crate) fn parse(self, url: &Url, body: &str) -> Result<Product, ShopError> {
        match self {
            Self::Eneba => eneba::parse(url, body),
            Self::Driffle => driffle::parse(url, body),
            Self::Xbox => Err(ShopError::Parse),
            Self::Custom(shop) => shop
                .read(url, body)
                .map(|p| p.product)
                .map_err(|_| ShopError::Parse),
        }
    }

    /// Candidates of one discovery run and the wait until the next one (None: the default of [`Self::discovery_every`]).
    pub(crate) async fn discover(
        self,
        shard: usize,
    ) -> Result<(Vec<(String, String)>, Option<i64>), ShopError> {
        let (mut found, wait) = match self {
            Self::Eneba => (eneba::discover(self, shard).await?, None),
            Self::Driffle => {
                let (found, wait) = driffle::discover(self, shard).await?;
                (found, Some(wait))
            }
            Self::Custom(shop) => shop.discover(shard).await?,
            // No index: every wish searches the store's catalog itself.
            Self::Xbox => (vec![], Some(30 * 86400)),
        };
        for (_, title) in &mut found {
            *title = match_key(title);
        }
        Ok((found, wait))
    }

    /// Whether the shop has a search for the products of a wish (Eneba); the others only discover.
    pub(crate) fn searches(self) -> bool {
        matches!(self, Self::Eneba | Self::Xbox)
            || matches!(self, Self::Custom(shop) if shop.searches())
    }

    /// One page of the shop's search for the names of a wish ([`crate::offers::Wish::names`], the first one is searched for,
    /// each is compared by [`match_key`]); `known` are indexed candidates the first page adds, `addon` marks an add-on.
    /// A shop without a search ([`Self::searches`]) finds nothing.
    pub(crate) async fn search_page(
        self,
        names: &[String],
        known: &[String],
        page: i64,
        country: &str,
        addon: bool,
    ) -> Result<SearchPage, ShopError> {
        match self {
            Self::Eneba => eneba::search_page(names, known, page, addon).await,
            Self::Xbox => xbox::search_page(names, country).await,
            Self::Custom(shop) => shop.search_page(names, known, page).await,
            Self::Driffle => Ok(SearchPage {
                urls: vec![],
                next_page: None,
            }),
        }
    }

    /// The only URLs with a query a shop client may request: Eneba's public search pages. Product links and every
    /// other endpoint stay query-free.
    fn allows_query(self, url: &Url) -> bool {
        match self {
            Self::Eneba => eneba::search_query(url),
            Self::Driffle | Self::Xbox => false,
            Self::Custom(shop) => shop.allows_query(url),
        }
    }

    /// Steady-state time between two discovery runs (a daily sitemap at Eneba, one of Driffle's 16 sitemaps).
    pub(crate) fn discovery_every(self, interval: i64) -> i64 {
        match self {
            Self::Eneba => interval.max(86400),
            Self::Driffle | Self::Custom(_) => driffle::SITEMAP_EVERY,
            Self::Xbox => 30 * 86400,
        }
    }

    /// The keys (`shop_candidate.title_key`) of the indexed products that belong to a wish with these names (Driffle slugs
    /// keep the region).
    pub(crate) fn candidate_keys(self, names: &[String]) -> Vec<String> {
        match self {
            Self::Eneba | Self::Xbox => names.iter().map(|name| match_key(name)).collect(),
            Self::Driffle | Self::Custom(_) => driffle::candidate_keys(names),
        }
    }
}

pub(crate) fn product_link(raw: &str) -> Option<(Shop<'static>, Url)> {
    Shop::ALL
        .into_iter()
        .find_map(|shop| Some((shop, shop.product_url(raw)?)))
}

/// One page of a search; each product gets its own durable job. Country preference never filters it.
pub(crate) struct SearchPage {
    pub urls: Vec<String>,
    pub next_page: Option<i64>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub(crate) struct Product {
    pub id: String,
    pub name: String,
    pub title: String,
    pub platform_ids: Vec<i64>,
    /// The shop names no platform at all (1.1.5): Eneba leaves it empty for some new Xbox Live keys. Not a PC-only product,
    /// the owner may confirm it ([`crate::offers::Wish::takes_key`]), it is never confirmed automatically.
    /// Always stored since 1.1.6, so a product of an older version is recognised and fetched again ([`refetch_unparsed`]).
    #[serde(default)]
    pub platform_unknown: bool,
    pub key_game: bool,
    /// An activation code for an add-on (1.1.6): the shop types it as DLC. A key for a DLC wish, never for a game wish
    /// ([`crate::offers::Wish::takes_key`]). Accounts, gifts and upgrades stay neither.
    #[serde(default)]
    pub addon: bool,
    pub region: Option<String>,
    pub allowed: Vec<String>,
    pub blocked: Vec<String>,
    pub purchase_country: Option<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub activation_from_title: bool,
    pub offers: Vec<Quote>,
    pub availability: Availability,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub(crate) struct Quote {
    pub id: String,
    pub cents: i64,
    pub seller: Option<String>,
    /// The regular price while a discount runs (1.5.0, the Xbox Store's MSRP above its list price); `None` otherwise.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub list_cents: Option<i64>,
    /// When the discount ends (Unix seconds, 1.5.0); `None` without a discount or without a known end.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub until: Option<i64>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Availability {
    InStock,
    SoldOut,
    Unknown,
}

impl Availability {
    pub(crate) fn as_str(self) -> &'static str {
        match self {
            Self::InStock => "in_stock",
            Self::SoldOut => "sold_out",
            Self::Unknown => "unknown",
        }
    }
}

impl Product {
    pub(crate) fn activation(&self, country: &str) -> &'static str {
        if !country.is_empty() && self.blocked.iter().any(|c| c == country) {
            "blocked"
        } else if !country.is_empty() && self.allowed.iter().any(|c| c == country) {
            "confirmed"
        } else {
            "unknown"
        }
    }

    /// Stable identity of a confirmed product: shop product id, key type and platforms.
    /// A renamed shop title keeps the confirmation (audit DQ-05).
    /// A product without platform data (1.1.5) carries a mark, so a confirmation of it does not hold once the shop names one.
    pub(crate) fn fingerprint(&self) -> String {
        let mut identity = serde_json::json!([2, self.id, self.key_game, self.platform_ids]);
        let marks = identity.as_array_mut().expect("array");
        if self.platform_unknown {
            marks.push("platform_unknown".into());
        }
        if self.addon {
            marks.push("addon".into());
        }
        hex::encode(crate::digest(&identity.to_string()))
    }

    /// Identity up to 0.5, which also contained the normalized title.
    fn legacy_fingerprint(&self) -> String {
        let identity = serde_json::json!([
            1,
            self.id,
            title_key(&self.title),
            self.key_game,
            self.platform_ids
        ]);
        hex::encode(crate::digest(&identity.to_string()))
    }
}

/// Fetches again at once the products stored before 1.1.6 that were no key game or named no platform (1.1.6): they may be
/// add-ons or keys without platform data, which an older version could not tell from accounts or PC products. A product
/// stored since carries both fields, so this runs once per link.
pub(crate) async fn refetch_unparsed(pool: &sqlx::SqlitePool) -> sqlx::Result<u64> {
    Ok(sqlx::query(
        "UPDATE shop_job SET due=0 WHERE link_id IN (SELECT id FROM offer_link WHERE latest IS NOT NULL AND review!='rejected'
        AND json_type(latest,'$.addon') IS NULL
        AND (json_extract(latest,'$.key_game')=0 OR json_array_length(latest,'$.platform_ids')=0))",
    )
    .execute(pool)
    .await?
    .rows_affected())
}

/// Move confirmations and price history from the 0.5 fingerprint to the stable one.
/// Idempotent: only rows that still carry the old fingerprint of their latest product change.
pub(crate) async fn upgrade_fingerprints(pool: &sqlx::SqlitePool) -> sqlx::Result<()> {
    let rows: Vec<(i64, String)> = sqlx::query_as(
        "SELECT id,latest FROM offer_link WHERE latest IS NOT NULL AND fingerprint IS NOT NULL",
    )
    .fetch_all(pool)
    .await?;
    // One statement per table whatever the number of links (PERF-08).
    let moves: Vec<_> = rows
        .into_iter()
        .filter_map(|(id, latest)| {
            let product = serde_json::from_str::<Product>(&latest).ok()?;
            Some(serde_json::json!({"id": id, "old": product.legacy_fingerprint(), "new": product.fingerprint()}))
        })
        .collect();
    let moves = serde_json::to_string(&moves).map_err(|e| sqlx::Error::Encode(e.into()))?;
    let mut tx = pool.begin().await?;
    sqlx::query(
        "UPDATE offer_link SET fingerprint=json_extract(m.value,'$.new') FROM json_each(?1) m
        WHERE offer_link.id=json_extract(m.value,'$.id') AND offer_link.fingerprint=json_extract(m.value,'$.old')",
    )
    .bind(&moves)
    .execute(&mut *tx)
    .await?;
    sqlx::query(
        "UPDATE OR IGNORE price_observation SET fingerprint=json_extract(m.value,'$.new') FROM json_each(?1) m
        WHERE price_observation.link_id=json_extract(m.value,'$.id') AND price_observation.fingerprint=json_extract(m.value,'$.old')",
    )
    .bind(&moves)
    .execute(&mut *tx)
    .await?;
    tx.commit().await
}

pub(crate) fn title_key(value: &str) -> String {
    value
        .split(|c: char| !c.is_alphanumeric())
        .filter(|token| !token.is_empty())
        .map(str::to_lowercase)
        .collect::<Vec<_>>()
        .join(" ")
}

/// A title key as shops write it in their addresses, without the apostrophe (1.6.1): "assassin s creed" is
/// "assassins creed", "don t starve" is "dont starve". Single letters elsewhere ("series x s", "s t a l k e r") stay.
pub(crate) fn join_apostrophes(key: &str) -> String {
    let mut words: Vec<String> = Vec::new();
    for token in key.split_whitespace() {
        match words.last_mut() {
            Some(word) if matches!(token, "s" | "t") && word.chars().count() > 1 => {
                word.push_str(token);
            }
            _ => words.push(token.into()),
        }
    }
    words.join(" ")
}

/// Brings the index of an older version to the keys of [`match_key`] (1.6.2). Those have no spaces, so this reads nothing
/// once it is done. An Eneba key is read again from the address, whose platform names an older version did not all know.
pub(crate) async fn upgrade_candidates(pool: &sqlx::SqlitePool) -> sqlx::Result<u64> {
    let rows: Vec<(String, String, String)> = sqlx::query_as(
        "SELECT source,url,title_key FROM shop_candidate WHERE instr(title_key,' ')>0",
    )
    .fetch_all(pool)
    .await?;
    let keys: Vec<_> = rows
        .into_iter()
        .map(|(source, url, key)| {
            let title = (source == Shop::Eneba.id())
                .then(|| eneba::address_title(&url))
                .flatten()
                .unwrap_or(key);
            serde_json::json!([source, url, match_key(&title)])
        })
        .collect();
    if keys.is_empty() {
        return Ok(0);
    }
    let keys = serde_json::to_string(&keys).map_err(|e| sqlx::Error::Encode(e.into()))?;
    Ok(sqlx::query(
        "UPDATE shop_candidate SET title_key=json_extract(k.value,'$[2]') FROM json_each(?) k
        WHERE shop_candidate.source=json_extract(k.value,'$[0]') AND shop_candidate.url=json_extract(k.value,'$[1]')",
    )
    .bind(keys)
    .execute(pool)
    .await?
    .rows_affected())
}

#[derive(Debug)]
pub(crate) enum ShopError {
    Network,
    NotFound,
    Throttled(i64),
    Denied,
    Parse,
}

impl ShopError {
    pub(crate) fn code(&self) -> &'static str {
        match self {
            Self::Network => "network",
            Self::NotFound => "not_found",
            Self::Throttled(_) => "rate_limited",
            Self::Denied => "access_denied",
            Self::Parse => "invalid_response",
        }
    }

    pub(crate) fn source_pause(&self) -> i64 {
        match self {
            Self::Throttled(seconds) => *seconds,
            Self::Denied => 3600,
            _ => 0,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn input_only_allows_fixed_shop_hosts_and_product_paths() {
        const ENEBA: &str = "https://www.eneba.com/xbox-forza-horizon-5-pc-xbox-live-key-global";
        assert_eq!(
            product_link(ENEBA).unwrap().1.path(),
            "/de/xbox-forza-horizon-5-pc-xbox-live-key-global"
        );
        for url in [
            "http://www.eneba.com/xbox-a-key-b",
            "https://127.0.0.1/xbox-a-key-b",
            "https://www.eneba.com.example.com/xbox-a-key-b",
            "https://www.eneba.com:8443/xbox-a-key-b",
            "https://x@www.eneba.com/xbox-a-key-b",
            "https://www.eneba.com/xbox-a-key-b?x=y",
            "https://www.eneba.com/de/search",
            "https://driffle.com/de/store/collection/xbox-games",
        ] {
            assert!(product_link(url).is_none(), "{url}");
        }
    }

    #[tokio::test]
    async fn fingerprint_upgrade_keeps_confirmations_and_history() {
        let pool = sqlx::sqlite::SqlitePoolOptions::new()
            .max_connections(1)
            .connect("sqlite::memory:")
            .await
            .unwrap();
        sqlx::migrate!("./migrations").run(&pool).await.unwrap();
        let product = Product {
            id: "p1".into(),
            name: "Game".into(),
            title: "game".into(),
            platform_ids: vec![169],
            platform_unknown: false,
            addon: false,
            key_game: true,
            region: None,
            allowed: vec!["DE".into()],
            blocked: vec![],
            activation_from_title: false,
            purchase_country: Some("DE".into()),
            offers: vec![],
            availability: Availability::InStock,
        };
        sqlx::query(
            "INSERT INTO game(id,manual_title,manual_key,created_at) VALUES('g','Game','game',0)",
        )
        .execute(&pool)
        .await
        .unwrap();
        sqlx::query(
            "INSERT INTO wishlist_item(id,game_id,platform_id,created_at) VALUES('w','g',169,0)",
        )
        .execute(&pool)
        .await
        .unwrap();
        let latest = serde_json::to_string(&product).unwrap();
        for (id, fingerprint) in [(1, product.legacy_fingerprint()), (2, "manual".to_string())] {
            sqlx::query("INSERT INTO offer_link(id,wish_id,source,url,review,fingerprint,latest) VALUES(?,'w','eneba',?,'confirmed',?,?)")
                .bind(id).bind(format!("https://www.eneba.com/de/xbox-game-{id}-key-global")).bind(&fingerprint).bind(&latest)
                .execute(&pool).await.unwrap();
            sqlx::query("INSERT INTO price_observation(link_id,product_id,observed_at,market,fingerprint,offers,activation,availability) VALUES(?,'p1',1,'DE',?,'[]','confirmed','in_stock')")
                .bind(id).bind(&fingerprint).execute(&pool).await.unwrap();
        }
        for _ in 0..2 {
            upgrade_fingerprints(&pool).await.unwrap();
        }
        let links: Vec<String> =
            sqlx::query_scalar("SELECT fingerprint FROM offer_link ORDER BY id")
                .fetch_all(&pool)
                .await
                .unwrap();
        let history: Vec<String> =
            sqlx::query_scalar("SELECT fingerprint FROM price_observation ORDER BY link_id")
                .fetch_all(&pool)
                .await
                .unwrap();
        let expected = [product.fingerprint(), "manual".to_string()];
        assert_eq!(links, expected);
        assert_eq!(history, expected);

        // 1.1.6: a product stored before 1.1.6 without a platform or not a key game is fetched again at once, once.
        let old = |platforms: &str, key: bool| {
            format!(
                r#"{{"id":"p","name":"n","title":"t","platform_ids":{platforms},"key_game":{key},"region":null,"allowed":[],"blocked":[],"purchase_country":null,"offers":[],"availability":"in_stock"}}"#
            )
        };
        let mut current = product.clone();
        current.platform_ids = vec![];
        current.platform_unknown = true;
        for (id, latest) in [
            (3, old("[]", true)),
            (4, old("[169]", false)),
            (5, old("[169]", true)),
            (6, serde_json::to_string(&current).unwrap()),
        ] {
            sqlx::query("INSERT INTO offer_link(id,wish_id,source,url,review,latest) VALUES(?,'w','eneba',?,'pending',?)")
                .bind(id).bind(format!("https://www.eneba.com/de/xbox-game-{id}-key-global")).bind(latest).execute(&pool).await.unwrap();
            sqlx::query("INSERT INTO shop_job(source,link_id,due) VALUES('eneba',?,999999)")
                .bind(id)
                .execute(&pool)
                .await
                .unwrap();
        }
        assert_eq!(refetch_unparsed(&pool).await.unwrap(), 2);
        let due: Vec<(i64, i64)> =
            sqlx::query_as("SELECT link_id,due FROM shop_job WHERE link_id>=3 ORDER BY link_id")
                .fetch_all(&pool)
                .await
                .unwrap();
        assert_eq!(due, [(3, 0), (4, 0), (5, 999999), (6, 999999)]);
    }

    /// 1.6.2: the index of an older version gets the shared spelling once; an Eneba key comes from the address again.
    #[tokio::test]
    async fn the_index_of_an_older_version_gets_the_new_keys() {
        let pool = sqlx::sqlite::SqlitePoolOptions::new()
            .max_connections(1)
            .connect("sqlite::memory:")
            .await
            .unwrap();
        sqlx::migrate!("./migrations").run(&pool).await.unwrap();
        for (source, url, key) in [
            (
                "eneba",
                "https://www.eneba.com/de/xbox-ghostrunner-2-brutal-edition-xbox-x-s-xbox-live-key-europe",
                "ghostrunner 2 brutal edition xbox x s",
            ),
            (
                "driffle",
                "https://driffle.com/de/dark-souls-iii-eu-xbox-one-xbox-live-digital-key-p1",
                "dark souls iii eu",
            ),
        ] {
            sqlx::query("INSERT INTO shop_candidate(source,url,title_key) VALUES(?,?,?)")
                .bind(source)
                .bind(url)
                .bind(key)
                .execute(&pool)
                .await
                .unwrap();
        }
        assert_eq!(upgrade_candidates(&pool).await.unwrap(), 2);
        assert_eq!(upgrade_candidates(&pool).await.unwrap(), 0);
        let keys: Vec<String> =
            sqlx::query_scalar("SELECT title_key FROM shop_candidate ORDER BY source")
                .fetch_all(&pool)
                .await
                .unwrap();
        assert_eq!(keys, ["darksouls3eu", "ghostrunner2brutaledition"]);
        let wanted = Shop::Eneba.candidate_keys(&["Ghostrunner II: Brutal Edition".into()]);
        assert!(wanted.contains(&keys[1]));
        assert!(
            Shop::Driffle
                .candidate_keys(&["Dark Souls III".into()])
                .contains(&keys[0])
        );
    }
}
