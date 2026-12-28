use crate::extract::{ApiJson, ApiPath};
use crate::{
    ApiError, ApiResult, Shared,
    eventlog::{self, Area, Level},
    internal, now, pricing,
    shops::{
        Product, Quote, Shop, custom::Registry, match_key, near_names, title_key, written_alike,
    },
};
use axum::{Json, extract::State, http::StatusCode};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sqlx::{AssertSqlSafe, FromRow, SqlitePool};
use std::collections::{BTreeMap, BTreeSet};

const BAD_URL: ApiError = ApiError(
    StatusCode::BAD_REQUEST,
    "Gib eine öffentliche Xbox-Key-Produktseite eines unterstützten Shops ein.",
);
const NOT_FOUND: ApiError = ApiError(StatusCode::NOT_FOUND, "Wunsch oder Angebot nicht gefunden.");
const CONFLICT: ApiError = ApiError(
    StatusCode::CONFLICT,
    "Titel, Edition, Produkttyp und Xbox-Plattform müssen übereinstimmen.",
);

#[derive(FromRow)]
pub(crate) struct Wish {
    platform_id: i64,
    manual_title: Option<String>,
    payload: Option<String>,
    /// [`Self::title_keys`], read once: a list compares many products with one wish.
    #[sqlx(skip)]
    keys: std::sync::OnceLock<Vec<String>>,
}

/// Why a shop product does not match a wish plainly (FUNC-01, FUNC-04), for the review dialog.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Mismatch {
    /// Neither the catalog title (or an alias) nor its standard edition.
    Title,
    /// Not a key for the wish's system; see [`Wish::takes_key`] for the ones the owner may still confirm.
    Platform,
    /// The shop names no platform (1.1.5); the owner may confirm it.
    PlatformUnknown,
    /// Not an activation code (an account, a gift, a top-up).
    KeyType,
    /// Possibly a same-titled game of another release year: the catalog knows one on the product's platform, or the
    /// key is an Xbox One key for an older system ([`Wish::same_release`]).
    Year,
}

/// Another catalog game a shop title could belong to (FUNC-01): its title keys, release year and platforms.
pub(crate) struct Peer {
    keys: Vec<String>,
    year: Option<i64>,
    platforms: Vec<i64>,
}

const XBOX_ONE: i64 = 49;
const XBOX_SERIES: i64 = 169;

/// Calendar year (UTC) of a Unix time; IGDB release dates are Unix times.
fn year(seconds: i64) -> i64 {
    crate::wishlist::civil(seconds).0
}

/// The spellings of a game that is no edition itself: its name and its standard edition.
fn with_standard(name: &str) -> [String; 3] {
    [
        name.to_owned(),
        format!("{name} Standard Edition"),
        format!("{name} Standard"),
    ]
}

/// The names a shop may give a catalog game: its own, and for everything that is no edition, bundle or add-on also its
/// standard edition (up to 1.6.1 only for main games).
fn game_names(game: &crate::catalog::provider::CatalogGame) -> Vec<String> {
    match game.kind.as_str() {
        "base_game" | "expanded_game" | "remake" | "remaster" | "port" | "standalone_expansion" => {
            with_standard(&game.name).into()
        }
        // The shops name an add-on with "DLC" behind it (1.6.2).
        "dlc" => vec![game.name.clone(), format!("{} DLC", game.name)],
        _ => vec![game.name.clone()],
    }
}

/// The exact title keys ([`match_key`]) of a catalog game.
fn name_keys(game: &crate::catalog::provider::CatalogGame) -> Vec<String> {
    game_names(game)
        .iter()
        .map(|name| match_key(name))
        .collect()
}

impl Wish {
    pub(crate) fn from_parts(
        platform_id: i64,
        manual_title: Option<String>,
        payload: Option<String>,
    ) -> Self {
        Self {
            platform_id,
            manual_title,
            payload,
            keys: Default::default(),
        }
    }

    pub(crate) fn platform_id(&self) -> i64 {
        self.platform_id
    }

    /// Name and cover of the game, for the page "Prüfen" (1.6.1).
    pub(crate) fn title(&self) -> (String, Option<String>) {
        match self.game() {
            Some(game) => (game.name, game.cover_url),
            None => (self.manual_title.clone().unwrap_or_default(), None),
        }
    }

    fn game(&self) -> Option<crate::catalog::provider::CatalogGame> {
        serde_json::from_str(self.payload.as_ref()?).ok()
    }

    /// The wish is an add-on (1.1.6, IGDB "DLC", "Expansion", "Pack / Addon"): its keys are the shops' add-on keys.
    pub(crate) fn addon(&self) -> bool {
        self.game().is_some_and(|game| game.kind == "dlc")
    }

    /// The wish is a part of an edition ("Einzelkauf prüfen", 1.7.0): no catalog game, but a product of the Microsoft
    /// catalog with its titles and every console it runs on ([`crate::parts`]).
    pub(crate) fn part(&self) -> bool {
        self.game().is_some_and(|game| game.igdb_id == 0)
    }

    /// An activation code of the wish's kind: a game key, or for an add-on wish also an add-on key (1.1.6).
    fn kind_matches(&self, product: &Product) -> bool {
        product.key_game || (product.addon && self.addon())
    }

    /// Every name a shop may give the wished product plainly: the catalog names ([`game_names`]) and the aliases, or the
    /// manual title. The first one is searched for; they are compared by [`match_key`].
    pub(crate) fn names(&self) -> Vec<String> {
        let Some(game) = self.game() else {
            return self
                .manual_title
                .iter()
                .flat_map(|title| with_standard(title))
                .collect();
        };
        if !game.selection_allowed() || !game.platforms.iter().any(|p| p.id == self.platform_id) {
            return vec![];
        }
        let mut names = game_names(&game);
        if game.kind != "edition" {
            names.extend(game.aliases);
        }
        names
    }

    /// The keys ([`match_key`]) of [`Self::names`].
    fn title_keys(&self) -> &[String] {
        self.keys
            .get_or_init(|| self.names().iter().map(|name| match_key(name)).collect())
    }

    /// The title keys up to 1.6.1. Only the identity of an alarm still holds them (`alerts`): other keys would start its
    /// price series again.
    pub(crate) fn alarm_keys(&self) -> Vec<String> {
        let Some(game) = self.game() else {
            return self.manual_title.iter().map(|s| title_key(s)).collect();
        };
        if !game.selection_allowed() || !game.platforms.iter().any(|p| p.id == self.platform_id) {
            return vec![];
        }
        let mut keys = vec![title_key(&game.name)];
        if game.kind != "edition" {
            keys.extend(game.aliases.iter().map(|alias| title_key(alias)));
            if game.kind == "base_game" {
                keys.push(format!("{} standard edition", keys[0]));
                keys.push(format!("{} standard", keys[0]));
            }
        }
        keys
    }

    /// Confirmed without the owner: the catalog title (or its standard edition), a key game, exactly the wish's
    /// platform, and no same-titled game of another year in the catalog ([`Self::same_release`], FUNC-01, 0.9.3).
    pub(crate) fn auto_matches(&self, product: &Product, peers: &[Peer]) -> bool {
        self.game().is_some_and(|game| {
            game.selection_allowed()
                && game.platforms.iter().any(|p| p.id == self.platform_id)
                && (name_keys(&game).contains(&match_key(&product.title))
                    || (game.igdb_id == 0 && self.title_matches(product)))
        }) && self.kind_matches(product)
            && (product.platform_ids.contains(&self.platform_id) || self.part_platform(product))
            && self.same_release(product, peers)
    }

    /// A product the owner may confirm: same title, a key game, for the wish's system. A wish for the Xbox 360 or the
    /// original Xbox also takes an Xbox One key (0.8.2): shops sell those classics as backward-compatible Xbox Live keys.
    /// Such a match is never confirmed automatically ([`Self::auto_matches`] stays exact), the owner checks it once.
    pub(crate) fn matches(&self, product: &Product) -> bool {
        self.kind_matches(product) && self.platform_matches(product) && self.title_matches(product)
    }

    /// The key names a console the part of an edition runs on: the same store product, whatever the wish's own console.
    /// A key without any platform stays unsure: nobody reviews the products of a part.
    fn part_platform(&self, product: &Product) -> bool {
        self.game().is_some_and(|game| {
            game.igdb_id == 0
                && game
                    .platforms
                    .iter()
                    .any(|p| product.platform_ids.contains(&p.id))
        })
    }

    fn platform_matches(&self, product: &Product) -> bool {
        product.platform_ids.contains(&self.platform_id)
            || self.part_platform(product)
            || (matches!(self.platform_id, 12 | 11) && product.platform_ids.contains(&XBOX_ONE))
    }

    fn title_matches(&self, product: &Product) -> bool {
        self.title_keys().contains(&match_key(&product.title))
    }

    /// An Xbox activation code the wish's system can use (FUNC-04, 0.9.3): the wish's platform, or an Xbox One key for
    /// an Xbox 360, original Xbox or Series X|S wish (backward compatible), or a key the shop names no platform for (1.1.5). Nothing else ever counts as a key price,
    /// not even confirmed by hand: accounts, gifts, PC-only products, Series-only keys for older systems.
    pub(crate) fn takes_key(&self, product: &Product) -> bool {
        self.kind_matches(product)
            && (self.platform_matches(product)
                || (self.platform_id == XBOX_SERIES && product.platform_ids.contains(&XBOX_ONE))
                || product.platform_unknown)
    }

    /// The product is the wished release and not a same-titled game of another year (FUNC-01, 0.9.3). The shops name no
    /// release year, so the catalog decides: another catalog game with the product's title on one of its platforms,
    /// released more than a year apart (or without a known date), makes the title ambiguous ("Doom" 1993 and 2016). An
    /// Xbox One key for an Xbox 360 or original Xbox wish may always be a newer game of the same name.
    pub(crate) fn same_release(&self, product: &Product, peers: &[Peer]) -> bool {
        if !product.platform_ids.contains(&self.platform_id) && !self.part_platform(product) {
            return false;
        }
        let wished = self
            .game()
            .and_then(|game| game.first_release_date)
            .map(year);
        let title = match_key(&product.title);
        // A number written differently may stand for another game, whatever its systems (1.6.2).
        let respelled = self
            .game()
            .is_some_and(|game| !written_alike(&game.name, &product.title));
        !peers.iter().any(|peer| {
            peer.keys.contains(&title)
                && (respelled
                    || peer
                        .platforms
                        .iter()
                        .any(|p| product.platform_ids.contains(p)))
                && !wished
                    .zip(peer.year)
                    .is_some_and(|(wished, other)| (wished - other).abs() <= 1)
        })
    }

    /// Every reason why the owner has to look at a product before it counts; empty for a plain match.
    pub(crate) fn mismatches(&self, product: &Product, peers: &[Peer]) -> Vec<Mismatch> {
        let mut reasons = vec![];
        if !self.title_matches(product) {
            reasons.push(Mismatch::Title);
        }
        if !self.platform_matches(product) {
            reasons.push(if product.platform_unknown {
                Mismatch::PlatformUnknown
            } else {
                Mismatch::Platform
            });
        }
        if !self.kind_matches(product) {
            reasons.push(Mismatch::KeyType);
        }
        if reasons.is_empty() && !self.same_release(product, peers) {
            reasons.push(Mismatch::Year);
        }
        reasons
    }
}

/// Other catalog games whose title a shop product of this wish could carry (see [`Wish::same_release`]). Reads the
/// catalog cache, which holds every game of the owner's searches; manual titles have none.
pub(crate) async fn peers<'e>(
    executor: impl sqlx::Executor<'e, Database = sqlx::Sqlite>,
    wish: &Wish,
) -> sqlx::Result<Vec<Peer>> {
    Ok(peers_of(executor, &[wish]).await?.pop().unwrap_or_default())
}

/// [`peers`] of many wishes, in their order, with one read of the catalog (1.6.1).
pub(crate) async fn peers_of<'e>(
    executor: impl sqlx::Executor<'e, Database = sqlx::Sqlite>,
    wishes: &[&Wish],
) -> sqlx::Result<Vec<Vec<Peer>>> {
    let games: Vec<Option<(i64, Vec<String>, String)>> = wishes
        .iter()
        .map(|wish| {
            wish.game()
                .map(|game| (game.igdb_id, name_keys(&game), longest_word(&game.name)))
        })
        .collect();
    let words: BTreeSet<&str> = games
        .iter()
        .flatten()
        .map(|(_, _, word)| word.as_str())
        .collect();
    if words.is_empty() {
        return Ok(wishes.iter().map(|_| vec![]).collect());
    }
    let rows: Vec<String> = sqlx::query_scalar(
        "SELECT payload FROM catalog_game WHERE EXISTS(SELECT 1 FROM json_each(?) w WHERE instr(lower(json_extract(payload,'$.name')),w.value)>0)",
    )
    .bind(serde_json::to_string(&words).unwrap_or_default())
    .fetch_all(executor)
    .await?;
    let others: Vec<_> = rows
        .iter()
        .filter_map(|raw| serde_json::from_str::<crate::catalog::provider::CatalogGame>(raw).ok())
        .filter(|other| other.selection_allowed())
        .map(|other| (other.igdb_id, name_keys(&other), other))
        .collect();
    Ok(games
        .iter()
        .map(|game| {
            let Some((id, keys, _)) = game else {
                return vec![];
            };
            others
                .iter()
                .filter(|(other, names, _)| {
                    other != id && names.iter().any(|name| keys.contains(name))
                })
                .map(|(_, names, other)| Peer {
                    keys: names.clone(),
                    year: other.first_release_date.map(year),
                    platforms: other.platforms.iter().map(|p| p.id).collect(),
                })
                .collect()
        })
        .collect())
}

/// The longest ASCII word of a name, a cheap prefilter for [`peers_of`] (SQLite's lower() folds ASCII only). Without the
/// words another spelling of the name lacks (numbers, "Game of the Year"); empty, which every name holds, when none is left.
fn longest_word(name: &str) -> String {
    title_key(name)
        .split(' ')
        .filter(|word| {
            word.is_ascii()
                && word.len() > 3
                && !matches!(*word, "game" | "year")
                && !word.bytes().all(|c| b"ivx0123456789".contains(&c))
        })
        .max_by_key(|word| word.len())
        .unwrap_or_default()
        .to_owned()
}

/// The title keys of every wish by item id, for [`search_names`].
pub(crate) async fn wished_keys(pool: &SqlitePool) -> sqlx::Result<BTreeMap<String, Vec<String>>> {
    let rows: Vec<ItemWish> = sqlx::query_as("SELECT w.id,w.platform_id,g.manual_title,c.payload FROM wishlist_item w JOIN game g ON g.id=w.game_id LEFT JOIN catalog_game c ON c.igdb_id=g.igdb_id WHERE w.state!='owned' AND g.part IS NULL")
        .fetch_all(pool).await?;
    Ok(rows
        .into_iter()
        .map(|row| (row.id, row.wish.title_keys().to_vec()))
        .collect())
}

/// The names a shop is searched for a wish: its own ([`Wish::names`]) and the ones that are usually the same product
/// ([`near_names`], 1.6.2). A near name that is another wish's own name belongs to that wish: a product is given to one
/// wish only, and "Deluxe" must not take what "Digital Deluxe Edition" waits for.
pub(crate) fn search_names(
    id: &str,
    wish: &Wish,
    wished: &BTreeMap<String, Vec<String>>,
) -> Vec<String> {
    let mut names = wish.names();
    // A part is priced without the owner's review, so only by its own names.
    if wish.part() {
        return names;
    }
    let near = names
        .first()
        .map(|name| near_names(name))
        .unwrap_or_default();
    names.extend(near.into_iter().filter(|name| {
        let key = match_key(name);
        !wished
            .iter()
            .any(|(other, keys)| other != id && keys.contains(&key))
    }));
    names
}

#[derive(FromRow)]
struct ItemWish {
    id: String,
    #[sqlx(flatten)]
    wish: Wish,
}

/// Wishes of many items, keyed by item id (`ids_json` is a JSON array of ids).
pub(crate) async fn wishes(
    pool: &SqlitePool,
    ids_json: &str,
) -> sqlx::Result<BTreeMap<String, Wish>> {
    let rows: Vec<ItemWish> = sqlx::query_as("SELECT w.id,w.platform_id,g.manual_title,COALESCE(c.payload,g.part) AS payload FROM wishlist_item w JOIN game g ON g.id=w.game_id LEFT JOIN catalog_game c ON c.igdb_id=g.igdb_id WHERE w.id IN (SELECT value FROM json_each(?))")
        .bind(ids_json).fetch_all(pool).await?;
    Ok(rows.into_iter().map(|row| (row.id, row.wish)).collect())
}

pub(crate) async fn wish(pool: &SqlitePool, id: &str) -> ApiResult<Wish> {
    sqlx::query_as("SELECT w.platform_id,g.manual_title,COALESCE(c.payload,g.part) AS payload FROM wishlist_item w JOIN game g ON g.id=w.game_id LEFT JOIN catalog_game c ON c.igdb_id=g.igdb_id WHERE w.id=?")
        .bind(id).fetch_optional(pool).await?.ok_or(NOT_FOUND)
}

#[derive(FromRow)]
struct ItemLink {
    wish_id: String,
    #[sqlx(flatten)]
    link: Link,
}

#[derive(FromRow)]
pub(crate) struct Link {
    pub id: i64,
    pub source: String,
    url: String,
    pub(crate) review: String,
    fingerprint: Option<String>,
    latest: Option<String>,
    confirmed_name: Option<String>,
    /// Confirmed by hand although the shop data does not match the wish (migration 0015).
    pub(crate) manual_match: bool,
    pub observed_at: Option<i64>,
    pub attempted_at: Option<i64>,
    pub last_error: Option<String>,
    pub enabled: bool,
    pub fee_estimation_enabled: bool,
    pub fee_basis_points: i64,
    /// The job of the link runs or waits ([`crate::jobs::pending`]); only [`links`] reads it.
    pub queued: bool,
    pub retry_at: i64,
    /// Price trend within the wish (migration 0016, [`crate::jobs::trend`]): 0 = mostly the cheapest of all regions, 1 = mostly
    /// twice that or more.
    #[sqlx(default)]
    pub cheap_score: f64,
    /// Interval of the next check in seconds (shop interval, price-trend pace; validity in the target country plays no part).
    #[sqlx(default)]
    pub check_every: Option<i64>,
    /// Interval factor of the job from the price trend (0.5 to 2, `shop_job.pace`); `None` without a job yet.
    #[sqlx(default)]
    pub pace: Option<f64>,
    /// An edition preview: checked half as often.
    #[sqlx(default)]
    pub preview: bool,
}
impl Link {
    /// Fingerprint stored at confirmation.
    pub(crate) fn fingerprint(&self) -> Option<&str> {
        self.fingerprint.as_deref()
    }
    /// The shop page of the offer.
    pub(crate) fn url(&self) -> &str {
        &self.url
    }
    /// The confirmed title, when the shop shows another one for the product since.
    pub(crate) fn renamed(&self, product: &Product) -> Option<&str> {
        self.confirmed_name
            .as_deref()
            .filter(|name| self.review == "confirmed" && *name != product.name)
    }
    pub(crate) fn product(&self) -> Option<Product> {
        serde_json::from_str(self.latest.as_deref()?).ok()
    }
    /// Confirmed for exactly this product: automatically matching, or matched by hand by the owner.
    pub(crate) fn confirmed(&self, wish: &Wish, product: &Product) -> bool {
        self.review == "confirmed"
            && (wish.matches(product) || self.manual_match)
            && self.fingerprint.as_deref() == Some(product.fingerprint().as_str())
    }
    /// How long an observation of this link counts as current ([`pricing::fresh_for`]).
    pub(crate) fn fresh_for(&self) -> i64 {
        pricing::fresh_for(self.check_every)
    }
    /// The last observation counts as current at `now`.
    pub(crate) fn fresh(&self, now: i64) -> bool {
        self.observed_at
            .is_some_and(|at| at <= now && now - at <= self.fresh_for())
    }
    /// Offers of this link the wish counts (FUNC-11): one per valid seller price of a confirmed product of an active
    /// shop. The wishlist and the tab Angebote both count with this rule.
    pub(crate) fn offer_count(&self, wish: &Wish, product: &Product) -> i64 {
        if !self.enabled || !self.confirmed(wish, product) {
            return 0;
        }
        product
            .offers
            .iter()
            .filter(|quote| pricing::valid_cents(quote.cents))
            .count() as i64
    }
    /// Score 0 to 100 (0.8.2) of a confirmed, measured product: how it does in the check plan. It follows the interval
    /// factor against the shop interval, `pace × 2` for a preview (see `jobs::trend::effective_interval`), on a log scale:
    /// factor 0.5 (steadily the cheapest of the game, checked twice as often) → 100, 1 (no trend yet, average) → 50,
    /// 2 (steadily the most expensive, or sold out; checked half as often) → 0. `None` for products that are not
    /// checked for a price: unconfirmed, rejected, switched-off shop, not measured yet.
    pub(crate) fn score(&self) -> Option<i64> {
        (self.review == "confirmed" && self.enabled && self.observed_at.is_some()).then(|| {
            let factor =
                self.pace.unwrap_or(1.0).clamp(0.5, 2.0) * if self.preview { 2.0 } else { 1.0 };
            (50.0 * (1.0 - factor.log2())).round().clamp(0.0, 100.0) as i64
        })
    }
    pub(crate) fn estimate(&self, cents: i64) -> Option<i64> {
        self.fee_estimation_enabled
            .then(|| with_fee(cents, self.fee_basis_points))
    }
    #[cfg(test)]
    pub(crate) fn fixture(
        id: i64,
        review: &str,
        fingerprint: Option<String>,
        observed_at: Option<i64>,
    ) -> Self {
        Self {
            id,
            source: "eneba".into(),
            url: String::new(),
            review: review.into(),
            fingerprint,
            latest: None,
            confirmed_name: None,
            manual_match: false,
            observed_at,
            attempted_at: observed_at,
            last_error: None,
            enabled: true,
            fee_estimation_enabled: false,
            fee_basis_points: 0,
            queued: false,
            retry_at: 0,
            cheap_score: 0.5,
            check_every: None,
            pace: None,
            preview: false,
        }
    }
}

/// Estimated total of a base price with the shop's fee in basis points, rounded to the cent.
pub(crate) fn with_fee(cents: i64, basis_points: i64) -> i64 {
    cents + (cents * basis_points + 5000) / 10000
}

/// Columns of [`Link`] for `offer_link l` joined with its shop (`s`, `p`), item (`t`) and job (`j`, optional);
/// `?1` is the item or the item ids. `queued` is the SQL of [`Link::queued`].
fn link_query(filter: &str, queued: &str) -> String {
    format!(
        "SELECT l.*, (s.enabled AND s.configured) AS enabled, s.fee_estimation_enabled, s.fee_basis_points, p.retry_at,
        COALESCE({queued},0) AS queued,
        CASE WHEN c.mode='browser' THEN s.poll_interval_seconds ELSE MIN({pmax},CAST(MIN(604800,MAX(MIN({min},s.poll_interval_seconds),ROUND(s.poll_interval_seconds
            *CASE WHEN t.state='preview' THEN 2 ELSE 1 END*j.pace))) AS INTEGER)*{factor}) END AS check_every,
        j.pace AS pace, t.state='preview' AS preview
        FROM offer_link l JOIN source_settings s ON s.id=l.source JOIN shop_state p ON p.source=l.source
        JOIN wishlist_item t ON t.id=l.wish_id LEFT JOIN custom_shop c ON c.id=l.source LEFT JOIN shop_job j ON j.link_id=l.id WHERE {filter} ORDER BY l.id",
        min = crate::jobs::trend::MIN_INTERVAL,
        pmax = crate::jobs::PRIORITY_MAX,
        factor = crate::jobs::ITEM_FACTOR
    )
}

/// Binds the clock placeholders `?2` to `?5` of the scheduler conditions after `?1`.
pub(crate) fn clock<'q, O>(
    query: sqlx::query::QueryAs<'q, sqlx::Sqlite, O, sqlx::sqlite::SqliteArguments>,
    ts: i64,
) -> sqlx::query::QueryAs<'q, sqlx::Sqlite, O, sqlx::sqlite::SqliteArguments> {
    query
        .bind(ts)
        .bind(ts / crate::DAY)
        .bind(crate::jobs::budget::daily_budget())
        .bind(ts - crate::jobs::REQUEST_WINDOW)
}

pub(crate) async fn links<'e>(
    executor: impl sqlx::Executor<'e, Database = sqlx::Sqlite>,
    id: &str,
    ts: i64,
) -> sqlx::Result<Vec<Link>> {
    // check_every follows jobs::trend::effective_interval: twice as long for an edition preview, times the price-trend pace,
    // between 15 minutes (or the shop interval) and a week; then times the priority factor (1.3.0), at most eight weeks.
    // A shop read only in the owner's browser keeps its interval: nothing checks it automatically.
    clock(
        sqlx::query_as(AssertSqlSafe(link_query(
            "l.wish_id=?1",
            &crate::jobs::pending(),
        )))
        .bind(id),
        ts,
    )
    .fetch_all(executor)
    .await
}

/// Links of many items in one query, keyed by item id; `queued` stays false.
pub(crate) async fn links_of_items(
    pool: &SqlitePool,
    ids_json: &str,
) -> sqlx::Result<BTreeMap<String, Vec<Link>>> {
    // Badges and the cart do not show whether a link is queued.
    let rows: Vec<ItemLink> = sqlx::query_as(AssertSqlSafe(link_query(
        "l.wish_id IN (SELECT value FROM json_each(?1))",
        "0",
    )))
    .bind(ids_json)
    .fetch_all(pool)
    .await?;
    let mut map: BTreeMap<String, Vec<Link>> = BTreeMap::new();
    for row in rows {
        map.entry(row.wish_id).or_default().push(row.link);
    }
    Ok(map)
}

pub(crate) async fn target(pool: &SqlitePool) -> ApiResult<String> {
    Ok(sqlx::query_scalar::<_, Option<String>>(
        "SELECT target_country FROM app_settings WHERE id=1",
    )
    .fetch_one(pool)
    .await?
    .unwrap_or_default())
}

#[derive(Serialize)]
struct OfferView {
    id: String,
    seller: Option<String>,
    base_cents: i64,
    estimated_total_cents: Option<i64>,
    /// Regular price and end of a running discount (1.5.0, Xbox Store).
    #[serde(skip_serializing_if = "Option::is_none")]
    list_cents: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    until: Option<i64>,
}
#[derive(Serialize)]
pub(crate) struct OffersView {
    links: Vec<Value>,
    histories: HistoryScopes,
    price_badge: crate::price_badges::PriceBadge,
    best_base: Option<i64>,
    best_estimate: Option<i64>,
    /// Lowest price that fails only on age or the latest fetch; never counts as best.
    last_known: Option<pricing::Best>,
    /// Offers of the wish by [`Link::offer_count`], the same number the wishlist shows (FUNC-11).
    offer_count: i64,
    target_country: String,
    discovery_running: bool,
    searches: Vec<Value>,
    sources: Vec<Value>,
}
#[derive(Serialize)]
struct HistoryScopes {
    preferred: Vec<crate::history::Point>,
    all: Vec<crate::history::Point>,
}

/// One observation for the history: link, time, quotes, availability, market, activation.
type Observation = (i64, i64, String, String, String, String);

/// The newest 180 observations of each confirmed link with its confirmed product, newest first, in one query (CODE-08).
async fn samples(
    pool: &SqlitePool,
    wish: &Wish,
    links: &[Link],
) -> sqlx::Result<BTreeMap<i64, Vec<Observation>>> {
    let wanted: Vec<(i64, String)> = links
        .iter()
        .filter_map(|link| {
            let product = link.product()?;
            link.confirmed(wish, &product)
                .then(|| (link.id, product.fingerprint()))
        })
        .collect();
    let rows: Vec<Observation> = sqlx::query_as(
        "SELECT o.link_id,o.observed_at,o.offers,o.availability,o.market,o.activation FROM json_each(?) w
        JOIN price_observation o ON o.id IN (SELECT x.id FROM price_observation x
            WHERE x.link_id=json_extract(w.value,'$[0]') AND x.fingerprint=json_extract(w.value,'$[1]')
            ORDER BY x.observed_at DESC LIMIT 180)
        ORDER BY o.link_id,o.observed_at DESC",
    )
    .bind(serde_json::to_string(&wanted).unwrap_or_default())
    .fetch_all(pool)
    .await?;
    let mut map: BTreeMap<i64, Vec<Observation>> = BTreeMap::new();
    for row in rows {
        map.entry(row.0).or_default().push(row);
    }
    Ok(map)
}

pub(crate) async fn list(
    State(state): State<Shared>,
    ApiPath(id): ApiPath<String>,
) -> ApiResult<Json<OffersView>> {
    let wish = wish(&state.pool, &id).await?;
    let target = target(&state.pool).await?;
    let t = now();
    // Refresh the activity window of a currently viewed preview; saved wishes are unaffected.
    sqlx::query("UPDATE wishlist_item SET viewed_at=? WHERE id=? AND state='preview' AND COALESCE(viewed_at,0)<? AND EXISTS(SELECT 1 FROM app_settings WHERE id=1 AND editions_enabled)")
        .bind(t)
        .bind(&id)
        .bind(t - 300)
        .execute(&state.pool)
        .await?;
    let registry = Registry::load(&state.pool).await?;
    let mut rows = Vec::new();
    let mut all_samples = Vec::new();
    let mut preferred_samples = Vec::new();
    let mut best_base = None;
    let mut best_estimate = None;
    let mut last_known: Option<pricing::Best> = None;
    let mut offer_count = 0;
    let scope = pricing::Scope::target(&target);
    let peers = peers(&state.pool, &wish).await?;
    let links = links(&state.pool, &id, t).await?;
    let assigned = assignments(&state.pool).await?;
    let mut samples = samples(&state.pool, &wish, &links).await?;
    for link in links {
        let product = link.product();
        let mismatch = product
            .as_ref()
            .map_or_else(Vec::new, |p| wish.mismatches(p, &peers));
        let confirmed = product.as_ref().is_some_and(|p| link.confirmed(&wish, p));
        offer_count += product.as_ref().map_or(0, |p| link.offer_count(&wish, p));
        let verdict = pricing::evaluate(&link, &wish, product.as_ref(), &scope, t);
        let anywhere = pricing::evaluate(
            &link,
            &wish,
            product.as_ref(),
            &pricing::Scope::AllRegions,
            t,
        );
        let eligible = verdict.eligible();
        if verdict.last_known()
            && let Some(cents) = product.as_ref().and_then(pricing::min_cents)
            && last_known.is_none_or(|known| cents < known.cents)
        {
            last_known = Some(pricing::Best {
                cents,
                link_id: link.id,
                observed_at: link.observed_at.unwrap_or_default(),
            });
        }
        let quotes: Vec<_> = product
            .iter()
            .flat_map(|p| &p.offers)
            .filter(|q| pricing::valid_cents(q.cents))
            .map(|q| {
                let estimate = link.estimate(q.cents);
                if eligible {
                    update_min(&mut best_base, q.cents);
                    if let Some(estimate) = estimate {
                        update_min(&mut best_estimate, estimate);
                    }
                }
                OfferView {
                    id: q.id.clone(),
                    seller: q.seller.clone(),
                    base_cents: q.cents,
                    estimated_total_cents: estimate,
                    list_cents: q.list_cents,
                    until: q.until,
                }
            })
            .collect();
        if confirmed && let Some(p) = &product {
            for (_, observed_at, offers, availability, market, activation) in
                samples.remove(&link.id).unwrap_or_default()
            {
                let offers: Vec<Quote> = serde_json::from_str(&offers).map_err(|_| internal())?;
                let cents = offers.into_iter().map(|q| q.cents).min();
                let sample = crate::history::Sample {
                    link_id: link.id,
                    observed_at,
                    fresh_for: link.fresh_for(),
                    base_cents: cents,
                    availability,
                    region: p.region.clone(),
                    source: link.source.clone(),
                };
                // The same market rule as the price (FUNC-02): an EU target counts observations of the EU market.
                if pricing::counts_in(&market, &activation, p, &target) {
                    preferred_samples.push(sample.clone());
                }
                all_samples.push(sample);
            }
        }
        // Other games that hold the same product (1.1.4): shown with a warning, a set-aside link holds nothing.
        let elsewhere = if link.review == "rejected" {
            Vec::new()
        } else {
            elsewhere(&assigned, &id, &link.source, &link.url)
        };
        let shop = registry.get(&link.source);
        rows.push(json!({"id":link.id,"source":link.source,
            "name":shop.map(Shop::name),"mode":shop.and_then(Shop::mode),"url":link.url,"assigned_elsewhere":elsewhere,
            "review": if confirmed { "confirmed" } else if link.review == "confirmed" { "pending" } else { &link.review },
            // A plain confirmation is enough; otherwise `mismatch` says why the owner has to look, and only a key for the
            // wish's system can be confirmed by hand at all (FUNC-01, FUNC-04). Without product data there is nothing to
            // confirm yet (1.6.3).
            "can_confirm":product.is_some() && mismatch.is_empty(),"mismatch":mismatch,"manual_allowed":product.as_ref().is_some_and(|p| wish.takes_key(p)),
            "manual_match":link.manual_match && confirmed,"eligible":eligible,"reasons":verdict,"queued":link.queued,"enabled":link.enabled,"cheap_score":link.cheap_score,"check_every":link.check_every,"score":link.score(),
            "observed_at":link.observed_at,"attempted_at":link.attempted_at,"last_error":link.last_error,
            "retry_at":link.retry_at,"stale":link.observed_at.is_some_and(|at| t - at > link.fresh_for()),
            "fresh_until":link.observed_at.map(|at| at.saturating_add(link.fresh_for())),
            // For the actions of a row (FUNC-03, RESP-14): the state of its data, whether it is a current price of
            // any region, and whether that region can be bought for the target country.
            "data_state":pricing::data_state(&link, product.as_ref(), t),"current":anywhere.eligible(),"fits_target":verdict.fits_target(),
            // A confirmed product the shop renamed since: the price counts, the title is worth a look.
            "renamed": product.as_ref().and_then(|p| link.renamed(p).map(|from| json!({"from":from,"to":p.name}))),
            "product": product.as_ref().map(|p| json!({"name":p.name,"region":p.region,
                "market":p.purchase_country,"activation":p.activation(&target),"availability":p.availability,"activation_from_title":p.activation_from_title})),
            "quotes":quotes}));
    }
    // The search of this item and the shop-wide discoveries, pending by the scheduler's own rule. A discovery
    // does not count for a paused item: what it finds waits for the end of the pause.
    type SearchRow = (
        bool,
        String,
        bool,
        i64,
        i64,
        Option<i64>,
        Option<String>,
        Option<i64>,
        bool,
    );
    let (discoveries, search_rows): (Vec<SearchRow>, Vec<SearchRow>) = clock(
        sqlx::query_as(AssertSqlSafe(format!(
            "SELECT j.wish_id IS NULL,j.source,s.enabled AND s.configured,j.due,j.lease_until,j.checked_at,
            COALESCE(j.last_error,p.last_error),j.result_count,COALESCE({},0) AND (j.wish_id IS NOT NULL OR EXISTS(
                SELECT 1 FROM wishlist_item w WHERE w.id=?1 AND (w.paused_at IS NULL OR w.paused_until<=?2)))
            FROM {} WHERE j.wish_id=?1 OR (j.wish_id IS NULL AND j.link_id IS NULL)",
            crate::jobs::pending(),
            crate::jobs::JOBS
        )))
        .bind(&id),
        t,
    )
    .fetch_all(&state.pool)
    .await?
    .into_iter()
    .partition(|row: &SearchRow| row.0);
    let discovery_running = discoveries.iter().any(|row| row.8);
    let searches = search_rows
        .into_iter()
        .map(|(_, source, enabled, due, lease, checked, error, count, pending)| {
            // A due search that does not wait (a pause, the budget or a retry holds it) is paused, never "queued".
            let status = if !enabled {
                "disabled"
            } else if lease > t {
                "searching"
            } else if checked.is_none() || due <= t {
                if !pending {
                    "paused"
                } else if error.is_some() {
                    "error"
                } else {
                    "queued"
                }
            } else if error.is_some() {
                "error"
            } else if count == Some(0) {
                "no_match"
            } else {
                "complete"
            };
            json!({"source":source,"status":status,"checked_at":checked,"last_error":error,"result_count":count})
        })
        .collect();
    let price_badge = crate::price_badges::load(&state, &id, &target).await?;
    Ok(Json(OffersView {
        price_badge,
        links: rows,
        histories: HistoryScopes {
            preferred: crate::history::minimum_series(&preferred_samples),
            all: crate::history::minimum_series(&all_samples),
        },
        best_base,
        best_estimate,
        last_known,
        offer_count,
        target_country: target,
        discovery_running,
        searches,
        sources: source_rows(&state.pool)
            .await?
            .into_iter()
            .map(|(id, status)| json!({"source":id,"status":status}))
            .collect(),
    }))
}

fn update_min(min: &mut Option<i64>, value: i64) {
    *min = Some(min.map_or(value, |old| old.min(value)));
}

/// A shop product assigned to a wish, for the duplicate check (1.1.4): a product belongs to one game of the list only.
#[derive(Serialize, FromRow, Clone)]
pub(crate) struct Assigned {
    wish_id: String,
    name: Option<String>,
    platform_id: i64,
    state: String,
    #[serde(skip)]
    source: String,
    #[serde(skip)]
    url: String,
}

impl Assigned {
    pub(crate) fn key(&self) -> String {
        product_key(&self.source, &self.url)
    }
    pub(crate) fn of(&self, wish: &str) -> bool {
        self.wish_id == wish
    }
    pub(crate) fn same_wish(&self, other: &Self) -> bool {
        self.wish_id == other.wish_id
    }
}

/// The product behind a link: Driffle keeps its product id ("…-p9896327") when it renames the slug, so the id counts.
pub(crate) fn product_key(source: &str, url: &str) -> String {
    match (source, url.rsplit_once("-p")) {
        ("driffle", Some((_, id))) => format!("driffle:{id}"),
        _ => format!("{source}:{url}"),
    }
}

/// Every assignment that counts: all links except those set aside ("Verwerfen"), in the order they were wished. The parts of
/// an edition (1.7.0) only compare prices and hold nothing.
pub(crate) async fn assignments<'e>(
    executor: impl sqlx::Executor<'e, Database = sqlx::Sqlite>,
) -> sqlx::Result<Vec<Assigned>> {
    sqlx::query_as(AssertSqlSafe(format!(
        "SELECT l.wish_id,l.source,l.url,{} AS name,w.platform_id,w.state
        FROM offer_link l JOIN wishlist_item w ON w.id=l.wish_id JOIN game g ON g.id=w.game_id
        LEFT JOIN catalog_game c ON c.igdb_id=g.igdb_id WHERE l.review!='rejected' AND g.part IS NULL ORDER BY w.created_at,l.id",
        eventlog::GAME_NAME
    )))
    .fetch_all(executor)
    .await
}

/// The other wishes that hold the product of `source`/`url`, each once.
pub(crate) fn elsewhere<'a>(
    all: &'a [Assigned],
    wish: &str,
    source: &str,
    url: &str,
) -> Vec<&'a Assigned> {
    let key = product_key(source, url);
    let mut found: Vec<&Assigned> = Vec::new();
    for entry in all {
        if entry.wish_id != wish
            && product_key(&entry.source, &entry.url) == key
            && !found.iter().any(|seen| seen.wish_id == entry.wish_id)
        {
            found.push(entry);
        }
    }
    found
}

/// The wishes holding each product ([`product_key`]), for checking many candidates at once: one pass over the
/// assignments instead of one per candidate (1.2.3; the discovery attachment held the write lock for that work).
#[derive(Default)]
pub(crate) struct Holders(std::collections::HashMap<String, Vec<String>>);

impl Holders {
    pub(crate) fn new(all: &[Assigned]) -> Self {
        let mut holders = Self::default();
        for entry in all {
            holders.add(&entry.wish_id, &entry.source, &entry.url);
        }
        holders
    }

    pub(crate) fn add(&mut self, wish: &str, source: &str, url: &str) {
        let wishes = self.0.entry(product_key(source, url)).or_default();
        if !wishes.iter().any(|held| held == wish) {
            wishes.push(wish.to_owned());
        }
    }

    /// Another wish holds the product and `wish` does not: the same as `!elsewhere(..).is_empty() && !holds(..)`.
    pub(crate) fn taken(&self, wish: &str, source: &str, url: &str) -> bool {
        self.0.get(&product_key(source, url)).is_some_and(|wishes| {
            wishes.iter().any(|held| held != wish) && !wishes.iter().any(|held| held == wish)
        })
    }
}

/// Whether `wish` holds the product of `source`/`url` already, under this address or another one of the shop.
pub(crate) fn holds(all: &[Assigned], wish: &str, source: &str, url: &str) -> bool {
    let key = product_key(source, url);
    all.iter()
        .any(|entry| entry.wish_id == wish && product_key(&entry.source, &entry.url) == key)
}

const ASSIGNED_ELSEWHERE: ApiError = ApiError(
    StatusCode::CONFLICT,
    "Dieses Produkt ist schon einem anderen Spiel deiner Liste zugeordnet. Doppelte Zuordnungen sind nicht möglich.",
);
const ASSIGNED_HERE: ApiError = ApiError(
    StatusCode::CONFLICT,
    "Dieses Produkt ist diesem Spiel schon zugeordnet.",
);

#[derive(Deserialize)]
pub(crate) struct AssignedQuery {
    url: String,
}
/// The check before adding a link by hand (1.1.4): whether the address is a product page at all, whether this wish has it
/// already, and which other games hold the same product. Read-only; the warning comes before the add.
pub(crate) async fn assigned(
    State(state): State<Shared>,
    ApiPath(id): ApiPath<String>,
    crate::extract::ApiQuery(query): crate::extract::ApiQuery<AssignedQuery>,
) -> ApiResult<Json<Value>> {
    wish(&state.pool, &id).await?;
    let registry = Registry::load(&state.pool).await?;
    let Some((shop, url)) = registry.product_link(query.url.trim()) else {
        return Ok(Json(json!({"valid":false,"here":false,"assigned":[]})));
    };
    let all = assignments(&state.pool).await?;
    Ok(Json(json!({
        "valid": true,
        "here": holds(&all, &id, shop.id(), url.as_str()),
        "assigned": elsewhere(&all, &id, shop.id(), url.as_str()),
    })))
}

#[derive(Deserialize)]
pub(crate) struct AddLink {
    url: String,
}
pub(crate) async fn add_link(
    State(state): State<Shared>,
    ApiPath(id): ApiPath<String>,
    ApiJson(input): ApiJson<AddLink>,
) -> ApiResult<StatusCode> {
    let registry = Registry::load(&state.pool).await?;
    let (shop, url) = registry.product_link(input.url.trim()).ok_or(BAD_URL)?;
    let enabled: bool =
        sqlx::query_scalar("SELECT enabled AND configured FROM source_settings WHERE id=?")
            .bind(shop.id())
            .fetch_optional(&state.pool)
            .await?
            .unwrap_or(false);
    if !enabled {
        return Err(ApiError(
            StatusCode::UNPROCESSABLE_ENTITY,
            "Schalte diesen Key-Shop zuerst unter Einstellungen › Key-Shops ein.",
        ));
    }
    crate::wishlist::require_unowned(&state.pool, &id).await?;
    wish(&state.pool, &id).await?;
    let mut tx = if matches!(shop, Shop::Custom(_)) {
        state.pool.begin_with("BEGIN IMMEDIATE").await?
    } else {
        state.pool.begin().await?
    };
    if let Shop::Custom(custom) = shop
        && !custom.current_and_enabled(&mut tx).await?
    {
        return Err(ApiError(
            StatusCode::CONFLICT,
            "Der Key-Shop wurde geändert. Prüfe den Link erneut.",
        ));
    }
    let link = insert_manual_link(&mut tx, shop, &id, &url).await?;
    tx.commit().await?;
    if link.is_some() {
        let game = eventlog::game(&state.pool, &id).await;
        log(
            &state,
            format!("{}-Link für {game} von Hand hinzugefügt", shop.name()),
        )
        .await;
    }
    Ok(StatusCode::ACCEPTED)
}

/// Insert a hand-picked product after the caller has checked the wish and the source.
pub(crate) async fn insert_manual_link(
    tx: &mut sqlx::Transaction<'_, sqlx::Sqlite>,
    shop: Shop<'_>,
    id: &str,
    url: &url::Url,
) -> ApiResult<Option<i64>> {
    // One game per product (1.1.4): a product another wish holds is not added here; the form warned before.
    let all = assignments(&mut **tx).await?;
    if !elsewhere(&all, id, shop.id(), url.as_str()).is_empty() {
        return Err(ASSIGNED_ELSEWHERE);
    }
    // Already here, also as the same Driffle product under another address of the shop.
    if holds(&all, id, shop.id(), url.as_str()) {
        return Err(ASSIGNED_HERE);
    }
    let link: Option<i64> = sqlx::query_scalar(
        "INSERT INTO offer_link(wish_id,source,url)
        SELECT ?,?,? WHERE (SELECT count(*) FROM offer_link WHERE wish_id=? AND auto_discovered=0)<16
        ON CONFLICT(wish_id,source,url) DO NOTHING RETURNING id",
    )
    .bind(id)
    .bind(shop.id())
    .bind(url.as_str())
    .bind(id)
    .fetch_optional(&mut **tx)
    .await?;
    // Adding a link by hand lifts an earlier deletion of the same product (migration 0020).
    sqlx::query("DELETE FROM offer_link_block WHERE wish_id=? AND source=? AND url=?")
        .bind(id)
        .bind(shop.id())
        .bind(url.as_str())
        .execute(&mut **tx)
        .await?;
    if let Some(link) = link.filter(|_| shop.is_server()) {
        // The first price of a link added by hand is a direct user action (module docs of `jobs`).
        sqlx::query("INSERT INTO shop_job(source,link_id,due,initial) VALUES(?,?,?,1)")
            .bind(shop.id())
            .bind(link)
            .bind(now())
            .execute(&mut **tx)
            .await?;
    } else if link.is_none() {
        let exists: bool =
            sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM offer_link WHERE wish_id=? AND url=?)")
                .bind(id)
                .bind(url.as_str())
                .fetch_one(&mut **tx)
                .await?;
        if !exists {
            return Err(ApiError(
                StatusCode::CONFLICT,
                "Pro Wunsch sind bis zu 16 manuell ergänzte Produktlinks möglich.",
            ));
        }
    }
    Ok(link)
}

#[derive(Deserialize)]
pub(crate) struct Review {
    decision: String,
    /// The owner looked at the product page and confirms a product whose shop data does not match automatically.
    #[serde(default)]
    manual: bool,
}
const MANUAL_REQUIRED: ApiError = ApiError(
    StatusCode::CONFLICT,
    "Die Shop-Daten passen nicht automatisch zum Spiel. Prüfe die Produktseite und bestätige die Zuordnung ausdrücklich.",
);
const NOT_A_KEY: ApiError = ApiError(
    StatusCode::UNPROCESSABLE_ENTITY,
    "Laut Shop ist das kein Xbox-Key für diese Plattform, etwa ein Konto, ein Geschenk oder ein Produkt nur für PC. Solche Angebote zählen nie als Key-Preis.",
);
pub(crate) async fn review(
    State(state): State<Shared>,
    ApiPath((id, link_id)): ApiPath<(String, i64)>,
    ApiJson(input): ApiJson<Review>,
) -> ApiResult<StatusCode> {
    crate::wishlist::require_unowned(&state.pool, &id).await?;
    let wish = wish(&state.pool, &id).await?;
    let link = links(&state.pool, &id, now())
        .await?
        .into_iter()
        .find(|l| l.id == link_id)
        .ok_or(NOT_FOUND)?;
    if input.decision == "confirmed" {
        let product = link.product().ok_or(CONFLICT)?;
        // FUNC-04: the key type and the platform hold for a confirmation by hand too.
        if !wish.takes_key(&product) {
            return Err(NOT_A_KEY);
        }
        let matching = wish
            .mismatches(&product, &peers(&state.pool, &wish).await?)
            .is_empty();
        if !matching && !input.manual {
            return Err(MANUAL_REQUIRED);
        }
        let changed = sqlx::query("UPDATE offer_link SET review='confirmed', fingerprint=?, confirmed_name=?, manual_match=? WHERE id=? AND wish_id=? AND latest=?")
            .bind(product.fingerprint()).bind(&product.name).bind(!matching).bind(link_id).bind(&id).bind(link.latest).execute(&state.pool).await?;
        if changed.rows_affected() == 0 {
            return Err(CONFLICT);
        }
        let how = if matching {
            "bestätigt"
        } else {
            "von Hand bestätigt"
        };
        log_review(&state, &id, link_id, how).await;
    } else if matches!(input.decision.as_str(), "rejected" | "pending") {
        sqlx::query("UPDATE offer_link SET review=?, fingerprint=NULL, confirmed_name=NULL, manual_match=0 WHERE id=? AND wish_id=?")
            .bind(&input.decision)
            .bind(link_id)
            .bind(&id)
            .execute(&state.pool)
            .await?;
        if input.decision == "pending" {
            sqlx::query("UPDATE shop_job SET due=MIN(due,?) WHERE link_id=? AND lease_until<=?")
                .bind(now())
                .bind(link_id)
                .bind(now())
                .execute(&state.pool)
                .await?;
        }
        let how = if input.decision == "rejected" {
            "abgelehnt"
        } else {
            "zur erneuten Prüfung zurückgesetzt"
        };
        log_review(&state, &id, link_id, how).await;
    } else {
        return Err(ApiError(
            StatusCode::BAD_REQUEST,
            "Ungültige Prüfentscheidung.",
        ));
    }
    Ok(StatusCode::NO_CONTENT)
}

async fn log(state: &Shared, message: String) {
    eventlog::record(&state.pool, Level::Info, Area::Offers, message).await;
}

/// "Eneba-Angebot (Global) für „Forza Horizon 5“ abgelehnt".
async fn log_review(state: &Shared, id: &str, link: i64, how: &str) {
    let offer = eventlog::offer(&state.pool, link).await;
    let game = eventlog::game(&state.pool, id).await;
    log(state, format!("{offer} für {game} {how}")).await;
}

/// Deletes a completely wrong product mapping with its price history. The automatic search does not
/// suggest the product for this wish again (`offer_link_block`); adding the link by hand lifts that.
pub(crate) async fn remove_link(
    State(state): State<Shared>,
    ApiPath((id, link_id)): ApiPath<(String, i64)>,
) -> ApiResult<StatusCode> {
    crate::wishlist::require_unowned(&state.pool, &id).await?;
    let mut tx = state.pool.begin().await?;
    let blocked = sqlx::query(
        "INSERT INTO offer_link_block(wish_id,source,url,blocked_at)
        SELECT wish_id,source,url,? FROM offer_link WHERE id=? AND wish_id=?
        ON CONFLICT(wish_id,source,url) DO UPDATE SET blocked_at=excluded.blocked_at",
    )
    .bind(now())
    .bind(link_id)
    .bind(&id)
    .execute(&mut *tx)
    .await?;
    if blocked.rows_affected() == 0 {
        return Err(NOT_FOUND);
    }
    let offer = eventlog::offer(&mut *tx, link_id).await;
    // Jobs and price observations go with the link (ON DELETE CASCADE).
    sqlx::query("DELETE FROM offer_link WHERE id=? AND wish_id=?")
        .bind(link_id)
        .bind(&id)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    let game = eventlog::game(&state.pool, &id).await;
    log(&state, format!("{offer} für {game} gelöscht")).await;
    Ok(StatusCode::NO_CONTENT)
}

/// A manual check skips searches and links fetched within this time.
const REFRESH_SPACING: i64 = 900;

/// The request counts from the moment the shop can start a job again (`?1` now, `?2` UTC day, `?3` default budget): while
/// it pauses after an error or its daily budget is used up, the request keeps its place at the front (1.6.3).
pub(crate) const REQUESTED_FROM: &str = "(SELECT MAX(?1,p.retry_at,CASE WHEN p.budget_day=?2 AND p.jobs_today>=COALESCE(s.daily_jobs,?3) THEN (?2+1)*86400 ELSE 0 END)
    FROM shop_state p JOIN source_settings s ON s.id=p.source WHERE p.source=shop_job.source)";

/// Puts every check of the items that did not run in the last 15 minutes to the front of the queue.
pub(crate) async fn request_checks(pool: &SqlitePool, ids: &[String], t: i64) -> sqlx::Result<()> {
    let ids = serde_json::to_string(ids).unwrap_or_default();
    // A requested refresh gets top priority, also for links whose last fetch failed. The whole
    // search run is a direct user action and bypasses pacing (module docs of `jobs`).
    for change in [
        format!("UPDATE shop_job SET due=MIN(due,?1),requested_at={REQUESTED_FROM},search_page=1,result_count=0,initial=1
            WHERE wish_id IN (SELECT value FROM json_each(?4)) AND lease_until<=?1 AND COALESCE(checked_at,0)<=?5"),
        format!("UPDATE shop_job SET due=MIN(due,?1),requested_at={REQUESTED_FROM} WHERE lease_until<=?1
            AND link_id IN (SELECT id FROM offer_link WHERE wish_id IN (SELECT value FROM json_each(?4)) AND review!='rejected' AND COALESCE(attempted_at,0)<=?5)"),
    ] {
        sqlx::query(AssertSqlSafe(change))
            .bind(t)
            .bind(t / crate::DAY)
            .bind(crate::jobs::budget::daily_budget())
            .bind(&ids)
            .bind(t - REFRESH_SPACING)
            .execute(pool)
            .await?;
    }
    Ok(())
}

/// POST /api/v1/wishlist/{id}/offers/refresh ("Jetzt prüfen"): the checks of the game go to the front of the queue.
/// Answers how many do (`queued`, running ones included) and how many were left out because they ran in the last
/// 15 minutes (`recent`); shops that are switched off count for neither.
pub(crate) async fn refresh(
    State(state): State<Shared>,
    ApiPath(id): ApiPath<String>,
) -> ApiResult<(StatusCode, Json<Value>)> {
    crate::wishlist::require_unowned(&state.pool, &id).await?;
    wish(&state.pool, &id).await?;
    let t = now();
    crate::jobs::attach::schedule_wish(&state.pool, &id).await?;
    request_checks(&state.pool, std::slice::from_ref(&id), t).await?;
    let (queued, recent): (i64, i64) = sqlx::query_as(AssertSqlSafe(format!(
        "SELECT COALESCE(SUM(j.requested_at>=?2 OR j.lease_until>?2),0),COALESCE(SUM(j.requested_at<?2 AND j.lease_until<=?2),0)
        FROM {} WHERE t.id=?1 AND s.enabled AND s.configured AND (j.link_id IS NULL OR l.review!='rejected')
        AND j.source NOT IN (SELECT id FROM custom_shop WHERE mode='browser')",
        crate::jobs::JOBS
    )))
    .bind(&id)
    .bind(t)
    .fetch_one(&state.pool)
    .await?;
    let game = eventlog::game(&state.pool, &id).await;
    log(&state, format!("Aktualisierung für {game} angefordert")).await;
    Ok((
        StatusCode::ACCEPTED,
        Json(json!({"queued": queued, "recent": recent})),
    ))
}

pub(crate) async fn source_rows(pool: &SqlitePool) -> ApiResult<Vec<(String, Value)>> {
    type ShopStatus = (String, bool, Option<i64>, Option<String>, i64);
    let rows: Vec<ShopStatus> = sqlx::query_as(
        "SELECT s.id,(s.enabled AND s.configured),p.last_success,p.last_error,p.retry_at FROM shop_state p JOIN source_settings s ON s.id=p.source WHERE s.configured=1")
        .fetch_all(pool).await?;
    let registry = Registry::load(pool).await?;
    Ok(rows.into_iter().filter(|(id,..)| registry.get(id).is_some()).map(|(id,enabled,success,error,retry)| {
        let status = if !enabled {"disabled"} else if retry > now() {"paused"} else if error.is_some() {"error"} else if success.is_some() {"ready"} else {"idle"};
        (id,json!({"state":status,"enabled":enabled,"last_success_at":success,"last_error":error,"retry_at":retry}))
    }).collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shops::{Availability, Quote};

    #[test]
    fn holders_decide_like_elsewhere_and_holds() {
        let entry = |wish: &str, source: &str, url: &str| Assigned {
            wish_id: wish.into(),
            name: None,
            platform_id: 169,
            state: "wished".into(),
            source: source.into(),
            url: url.into(),
        };
        let all = vec![
            entry("a", "eneba", "https://www.eneba.com/de/xbox-one-key"),
            entry("b", "eneba", "https://www.eneba.com/de/xbox-one-key"),
            entry("b", "driffle", "https://driffle.com/game-old-name-p100"),
            entry("c", "eneba", "https://www.eneba.com/de/xbox-two-key"),
            entry("c", "eneba", "https://www.eneba.com/de/xbox-two-key"),
        ];
        let holders = Holders::new(&all);
        for wish in ["a", "b", "c", "d"] {
            for (source, url) in [
                ("eneba", "https://www.eneba.com/de/xbox-one-key"),
                ("eneba", "https://www.eneba.com/de/xbox-two-key"),
                ("eneba", "https://www.eneba.com/de/xbox-new-key"),
                // The same Driffle product under a renamed slug.
                ("driffle", "https://driffle.com/game-new-name-p100"),
                ("driffle", "https://driffle.com/game-other-p200"),
            ] {
                let old = !elsewhere(&all, wish, source, url).is_empty()
                    && !holds(&all, wish, source, url);
                assert_eq!(
                    holders.taken(wish, source, url),
                    old,
                    "{wish} {source} {url}"
                );
            }
        }
        // A link added during the batch counts for the next wish.
        let mut holders = Holders::default();
        assert!(!holders.taken("x", "eneba", "https://www.eneba.com/de/xbox-new-key"));
        holders.add("x", "eneba", "https://www.eneba.com/de/xbox-new-key");
        assert!(holders.taken("y", "eneba", "https://www.eneba.com/de/xbox-new-key"));
        assert!(!holders.taken("x", "eneba", "https://www.eneba.com/de/xbox-new-key"));
    }

    #[test]
    fn older_xbox_wishes_take_backward_compatible_one_keys_but_only_by_hand() {
        let payload=serde_json::json!({"igdb_id":1,"name":"Fable Anniversary","slug":null,"summary":null,"first_release_date":null,
            "platforms":[{"id":12,"name":"Xbox 360"},{"id":11,"name":"Xbox"}],"aliases":[],"cover_url":null,
            "version_parent":null,"edition_name":null,"kind":"base_game","fetched_at":0}).to_string();
        let mut product = Product {
            id: "fable".into(),
            name: "Fable Anniversary XBOX LIVE Key ARGENTINA".into(),
            title: "Fable Anniversary".into(),
            platform_ids: vec![49, 169],
            platform_unknown: false,
            addon: false,
            key_game: true,
            region: None,
            allowed: vec![],
            blocked: vec![],
            activation_from_title: false,
            purchase_country: None,
            offers: vec![],
            availability: Availability::Unknown,
        };
        for platform in [12, 11] {
            let wish = Wish::from_parts(platform, None, Some(payload.clone()));
            assert!(wish.matches(&product), "{platform}: confirm by hand");
            assert!(
                !wish.auto_matches(&product, &[]),
                "{platform}: never automatically"
            );
        }
        // Only Series X|S: no Xbox One key, no match; a real 360 key matches the 360 wish automatically.
        product.platform_ids = vec![169];
        assert!(!Wish::from_parts(12, None, Some(payload.clone())).matches(&product));
        product.platform_ids = vec![12];
        assert!(Wish::from_parts(12, None, Some(payload.clone())).auto_matches(&product, &[]));
        assert!(!Wish::from_parts(11, None, Some(payload)).matches(&product));
    }

    fn catalog(name: &str, kind: &str, platforms: &[i64], released: Option<i64>) -> String {
        serde_json::json!({"igdb_id":1,"name":name,"slug":null,"summary":null,"first_release_date":released,
            "platforms":platforms.iter().map(|p| serde_json::json!({"id":p,"name":"x"})).collect::<Vec<_>>(),
            "aliases":[],"cover_url":null,"version_parent":null,"edition_name":null,"kind":kind,"fetched_at":0})
        .to_string()
    }
    fn key(title: &str, platforms: &[i64]) -> Product {
        Product {
            id: "p".into(),
            name: title.into(),
            title: title.into(),
            platform_ids: platforms.to_vec(),
            platform_unknown: false,
            addon: false,
            key_game: true,
            region: None,
            allowed: vec![],
            blocked: vec![],
            activation_from_title: false,
            purchase_country: None,
            offers: vec![],
            availability: Availability::Unknown,
        }
    }
    fn peer(name: &str, released: Option<i64>, platforms: &[i64]) -> Peer {
        let game: crate::catalog::provider::CatalogGame =
            serde_json::from_str(&catalog(name, "base_game", platforms, released)).unwrap();
        Peer {
            keys: name_keys(&game),
            year: released.map(year),
            platforms: platforms.to_vec(),
        }
    }
    const DEC_1993: i64 = 755_481_600;
    const MAY_2016: i64 = 1_463_097_600;
    const NOV_2005: i64 = 1_130_803_200;
    const NOV_2017: i64 = 1_510_617_600;

    /// FUNC-01, audit probes A and B (`evidence/functional/matching-probes.txt`): same title, other release.
    #[test]
    fn same_titled_games_of_another_year_are_never_confirmed_automatically_func01() {
        assert_eq!(
            (year(DEC_1993), year(MAY_2016), year(0)),
            (1993, 2016, 1970)
        );
        // A: the Doom of 1993 is wished on the Xbox One, the shop sells "DOOM" (2016); the catalog knows both.
        let doom = Wish::from_parts(
            49,
            None,
            Some(catalog("Doom", "base_game", &[49, 12], Some(DEC_1993))),
        );
        let reboot = [peer("DOOM", Some(MAY_2016), &[49, 6, 48])];
        let p = key("doom", &[49]);
        assert!(
            !doom.auto_matches(&p, &reboot),
            "probe A was true up to 0.9.2"
        );
        assert!(doom.matches(&p), "the owner can still confirm it");
        assert_eq!(doom.mismatches(&p, &reboot), [Mismatch::Year]);
        assert!(
            doom.auto_matches(&p, &[]),
            "alone in the catalog: as before"
        );
        // A port within a year, or the other game on another system only, is no other release.
        assert!(doom.auto_matches(&p, &[peer("Doom", Some(DEC_1993 + 200 * 86400), &[49])]));
        assert!(doom.auto_matches(&p, &[peer("Doom", Some(MAY_2016), &[6])]));
        // An undated namesake cannot be told apart.
        assert!(!doom.auto_matches(&p, &[peer("Doom", None, &[49])]));
        // B: an original-Xbox wish for Battlefront II (2005) and the One key of the 2017 game: no plain match.
        let battlefront = Wish::from_parts(
            11,
            None,
            Some(catalog(
                "Star Wars: Battlefront II",
                "base_game",
                &[11, 14],
                Some(NOV_2005),
            )),
        );
        let one = key("star wars battlefront ii", &[49, 169]);
        let newer = [peer(
            "Star Wars Battlefront II",
            Some(NOV_2017),
            &[49, 6, 48],
        )];
        assert!(!battlefront.auto_matches(&one, &newer));
        assert_eq!(battlefront.mismatches(&one, &newer), [Mismatch::Year]);
        // The 360/original-Xbox rule only with a known same release: an Xbox One key may always be a newer namesake.
        let fable = Wish::from_parts(
            12,
            None,
            Some(catalog("Fable II", "base_game", &[12], Some(1_224_633_600))),
        );
        let fable_key = key("fable ii", &[49, 169]);
        assert!(fable.matches(&fable_key));
        assert_eq!(fable.mismatches(&fable_key, &[]), [Mismatch::Year]);
        assert!(fable.mismatches(&key("fable ii", &[12]), &[]).is_empty());
    }

    /// 1.6.2: the catalog and the shops write numbers, signs and publishers differently.
    #[test]
    fn another_spelling_of_the_title_is_the_same_product() {
        let brutal = Wish::from_parts(
            169,
            None,
            Some(catalog(
                "Ghostrunner II: Brutal Edition",
                "edition",
                &[169],
                None,
            )),
        );
        assert!(brutal.auto_matches(&key("ghostrunner 2 brutal edition", &[169]), &[]));
        for other in [
            "ghostrunner 2",
            "ghostrunner 2 deluxe edition",
            "ghostrunner brutal edition",
        ] {
            let product = key(other, &[169]);
            assert_eq!(
                brutal.mismatches(&product, &[]),
                [Mismatch::Title],
                "{other}"
            );
        }
        // A standard edition is the game itself, also for a remake or a title typed by hand; the latter waits for the owner.
        let remake = Wish::from_parts(
            169,
            None,
            Some(catalog("Dead Space", "remake", &[169], None)),
        );
        assert!(remake.auto_matches(&key("dead space standard edition", &[169]), &[]));
        let typed = Wish::from_parts(169, Some("MLB The Show 26".into()), None);
        let standard = key("mlb the show 26 standard edition", &[169]);
        assert!(typed.matches(&standard) && !typed.auto_matches(&standard, &[]));
        // The same title in another spelling is still a namesake of another year.
        let doom = Wish::from_parts(
            49,
            None,
            Some(catalog("Doom II", "base_game", &[49], Some(DEC_1993))),
        );
        let newer = [peer("DOOM 2", Some(MAY_2016), &[49])];
        assert!(!doom.auto_matches(&key("doom 2", &[49]), &newer));
        // Even on another system only, once the shop writes the number differently.
        let elsewhere = [peer("DOOM 2", Some(MAY_2016), &[12])];
        assert!(!doom.auto_matches(&key("doom 2", &[49]), &elsewhere));
        assert!(doom.auto_matches(&key("doom ii", &[49]), &elsewhere));
        // "Modern Warfare 3" is another game than "Modern Warfare III": only by hand.
        let warfare = Wish::from_parts(
            169,
            None,
            Some(catalog(
                "Call of Duty: Modern Warfare III",
                "base_game",
                &[169],
                None,
            )),
        );
        let older = key("call of duty modern warfare 3", &[49, 169]);
        assert!(!warfare.auto_matches(&older, &[]));
        assert_eq!(warfare.mismatches(&older, &[]), [Mismatch::Title]);
    }

    #[test]
    fn a_near_name_never_takes_the_product_of_another_wish() {
        let deluxe = Wish::from_parts(
            169,
            None,
            Some(catalog(
                "Hogwarts Legacy: Deluxe Edition",
                "edition",
                &[169],
                None,
            )),
        );
        let digital = match_key("Hogwarts Legacy: Digital Deluxe Edition");
        let has = |wished: &BTreeMap<String, Vec<String>>| {
            search_names("a", &deluxe, wished)
                .iter()
                .any(|name| match_key(name) == digital)
        };
        let own = ("a".to_owned(), deluxe.title_keys().to_vec());
        assert!(has(&BTreeMap::from([own.clone()])));
        assert!(!has(&BTreeMap::from([
            own,
            ("b".to_owned(), vec![digital.clone()])
        ])));
        // Such a product is never confirmed automatically.
        let product = key("hogwarts legacy digital deluxe edition", &[169]);
        assert!(!deluxe.auto_matches(&product, &[]));
        assert_eq!(deluxe.mismatches(&product, &[]), [Mismatch::Title]);
    }

    /// FUNC-04: only an Xbox key for the wish's system can be confirmed by hand; the reasons say why not.
    #[test]
    fn accounts_and_pc_products_cannot_be_confirmed_by_hand_func04() {
        let forza = Wish::from_parts(
            169,
            None,
            Some(catalog("Forza Horizon 5", "base_game", &[169, 49, 6], None)),
        );
        let mut account = key("forza horizon 5", &[169]);
        account.key_game = false;
        assert!(!forza.takes_key(&account));
        assert_eq!(forza.mismatches(&account, &[]), [Mismatch::KeyType]);
        let pc = key("forza horizon 5", &[6]);
        assert!(!forza.takes_key(&pc));
        assert_eq!(forza.mismatches(&pc, &[]), [Mismatch::Platform]);
        let one = key("forza horizon 5", &[49]);
        assert!(
            forza.takes_key(&one),
            "a One key runs on the Series X|S: by hand"
        );
        assert_eq!(forza.mismatches(&one, &[]), [Mismatch::Platform]);
        let bundle = key("forza horizon 5 deluxe bundle", &[169]);
        assert!(forza.takes_key(&bundle));
        assert_eq!(forza.mismatches(&bundle, &[]), [Mismatch::Title]);
        // A Series-only key does not run on the Xbox One.
        let older = Wish::from_parts(
            49,
            None,
            Some(catalog("Forza Horizon 5", "base_game", &[169, 49], None)),
        );
        assert!(!older.takes_key(&key("forza horizon 5", &[169])));
        // 1.1.5: no platform named at all is not a PC product: confirmable by hand, never automatically.
        let mut unnamed = key("forza horizon 5", &[]);
        unnamed.platform_unknown = true;
        assert!(forza.takes_key(&unnamed) && older.takes_key(&unnamed));
        assert!(!forza.auto_matches(&unnamed, &[]));
        assert_eq!(forza.mismatches(&unnamed, &[]), [Mismatch::PlatformUnknown]);
        unnamed.key_game = false;
        assert!(!forza.takes_key(&unnamed));
    }

    /// 1.1.6: an add-on wish takes the shops' add-on keys by its own title; a game wish never does.
    #[test]
    fn an_add_on_wish_takes_add_on_keys() {
        let dlc = Wish::from_parts(
            169,
            None,
            Some(catalog("Forza Horizon 5: Hot Wheels", "dlc", &[169], None)),
        );
        let mut addon = key("forza horizon 5 hot wheels", &[169]);
        addon.key_game = false;
        addon.addon = true;
        assert!(dlc.auto_matches(&addon, &[]) && dlc.takes_key(&addon));
        assert!(dlc.mismatches(&addon, &[]).is_empty());
        let mut suffixed = addon.clone();
        suffixed.title = "forza horizon 5 hot wheels dlc".into();
        assert!(dlc.auto_matches(&suffixed, &[]));
        let forza = Wish::from_parts(
            169,
            None,
            Some(catalog("Forza Horizon 5", "base_game", &[169], None)),
        );
        let mut named = addon.clone();
        named.title = "forza horizon 5".into();
        assert!(!forza.takes_key(&named) && !forza.auto_matches(&named, &[]));
        assert!(!forza.names().iter().any(|name| name.contains("DLC")));
        assert_eq!(forza.mismatches(&named, &[]), [Mismatch::KeyType]);
        // A game key of the add-on's title (Eneba types some add-ons as games) counts as well.
        assert!(dlc.auto_matches(&key("forza horizon 5 hot wheels", &[169]), &[]));
    }

    /// 1.1.1: a bundle without a parent game (IGDB lists "Final Fantasy VII Remake Intergrade" this way) is matched by its
    /// own title only. It never takes the keys of the game it contains, nor that game the bundle's keys.
    #[test]
    fn a_bundle_is_matched_by_its_own_title_only() {
        let intergrade = Wish::from_parts(
            169,
            None,
            Some(catalog(
                "Final Fantasy VII Remake Intergrade",
                "bundle",
                &[169],
                None,
            )),
        );
        let bundle_key = key("final fantasy vii remake intergrade", &[169]);
        assert!(intergrade.auto_matches(&bundle_key, &[]));
        let remake_key = key("final fantasy vii remake", &[169]);
        assert!(!intergrade.auto_matches(&remake_key, &[]));
        assert_eq!(intergrade.mismatches(&remake_key, &[]), [Mismatch::Title]);
        let remake = Wish::from_parts(
            169,
            None,
            Some(catalog(
                "Final Fantasy VII Remake",
                "base_game",
                &[169],
                None,
            )),
        );
        assert!(!remake.auto_matches(&bundle_key, &[]));
        assert_eq!(remake.mismatches(&bundle_key, &[]), [Mismatch::Title]);
    }

    #[test]
    fn score_follows_the_check_interval_factor() {
        let mut link = Link::fixture(1, "confirmed", None, Some(1));
        for (pace, preview, score) in [
            (Some(0.5), false, 100),
            (Some(0.707), false, 75),
            (Some(1.0), false, 50),
            (None, false, 50),
            (Some(1.414), false, 25),
            (Some(2.0), false, 0),
            (Some(0.5), true, 50),
            (Some(1.0), true, 0),
        ] {
            link.pace = pace;
            link.preview = preview;
            assert_eq!(link.score(), Some(score), "{pace:?} {preview}");
        }
        assert_eq!(Link::fixture(1, "pending", None, Some(1)).score(), None);
        assert_eq!(
            Link::fixture(1, "confirmed", None, None).score(),
            None,
            "not measured yet"
        );
        link.enabled = false;
        assert_eq!(link.score(), None, "switched-off shop");
    }

    #[test]
    fn automatic_confirmation_requires_catalog_identity() {
        let payload=serde_json::json!({"igdb_id":1,"name":"Forza Horizon 5","slug":null,"summary":null,"first_release_date":null,
            "platforms":[{"id":169,"name":"Xbox Series X|S"}],"aliases":["Unrelated Name"],"cover_url":null,
            "version_parent":null,"edition_name":null,"kind":"base_game","fetched_at":0}).to_string();
        let wish = Wish::from_parts(169, None, Some(payload));
        let mut p = Product {
            id: "test".into(),
            name: "Forza Horizon 5".into(),
            title: "Forza Horizon 5".into(),
            platform_ids: vec![169],
            platform_unknown: false,
            addon: false,
            key_game: true,
            region: None,
            allowed: vec![],
            blocked: vec![],
            activation_from_title: false,
            purchase_country: None,
            offers: vec![],
            availability: Availability::Unknown,
        };
        assert!(wish.auto_matches(&p, &[]));
        assert!(!Wish::from_parts(169, Some("Forza Horizon 5".into()), None).auto_matches(&p, &[]));
        for title in [
            "Forza Horizon 5 Premium Edition",
            "Forza Horizon 5 Remaster",
            "Forza Horizon 6",
            "Unrelated Name",
        ] {
            p.title = title.into();
            assert!(!wish.auto_matches(&p, &[]));
        }
        p.title = "Forza Horizon 5".into();
        p.platform_ids = vec![6];
        assert!(!wish.auto_matches(&p, &[]));
        p.platform_ids = vec![169];
        p.key_game = false;
        assert!(!wish.auto_matches(&p, &[]));
    }
    #[test]
    fn exact_product_scope_and_price_quality() {
        let wish = Wish::from_parts(169, Some("Forza Horizon 5".into()), None);
        let mut product = Product {
            id: "test".into(),
            name: "Forza Horizon 5".into(),
            title: "Forza Horizon 5".into(),
            platform_ids: vec![169, 49],
            platform_unknown: false,
            addon: false,
            key_game: true,
            region: Some("Global".into()),
            allowed: vec!["DE".into()],
            blocked: vec![],
            activation_from_title: false,
            purchase_country: Some("DE".into()),
            offers: vec![Quote {
                id: "offer".into(),
                cents: 2392,
                seller: None,
                ..Default::default()
            }],
            availability: Availability::InStock,
        };
        let mut link = Link {
            id: 1,
            source: "eneba".into(),
            url: "".into(),
            review: "confirmed".into(),
            fingerprint: Some(product.fingerprint()),
            latest: None,
            confirmed_name: None,
            manual_match: false,
            observed_at: Some(200),
            attempted_at: Some(200),
            last_error: None,
            enabled: true,
            fee_estimation_enabled: true,
            fee_basis_points: 200,
            queued: false,
            retry_at: 0,
            cheap_score: 0.5,
            check_every: None,
            pace: None,
            preview: false,
        };
        assert_eq!(link.estimate(2392), Some(2440));
        link.fee_estimation_enabled = false;
        assert_eq!(link.estimate(2392), None);
        assert!(link.confirmed(&wish, &product));
        for title in [
            "Forza Horizon 5 Premium Edition",
            "Forza Horizon 5 Remastered",
            "Forza Horizon 6",
            "Forza Horizon 5: Hot Wheels",
            "Forza Horizon 5 Premium Add-On Bundle",
            "Forza Horizon 5 Account",
        ] {
            product.title = title.into();
            assert!(!wish.matches(&product), "{title}");
        }
        product.title = "Forza Horizon 5".into();
        product.platform_ids = vec![6];
        assert!(!wish.matches(&product));
        product.platform_ids = vec![169];
        product.key_game = false;
        assert!(!wish.matches(&product));
        assert!(!link.confirmed(&wish, &product), "the fingerprint changed");
        // Confirmed by hand: counts although the shop data does not match, for exactly this product.
        product.key_game = true;
        product.platform_ids = vec![169, 49];
        product.title = "Forza Horizon 5 Premium Edition".into();
        link.manual_match = true;
        assert!(link.confirmed(&wish, &product));
        link.manual_match = false;
        assert!(!link.confirmed(&wish, &product));
    }
}
