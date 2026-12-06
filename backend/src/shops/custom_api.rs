use super::{
    Product, Shop, ShopError,
    custom::{Config, CustomShop, Discovery, Mode, Registry, name_key},
    generic::{Parsed, ReadError},
    http::PublicClient,
};
use crate::{
    ApiError, ApiResult, Shared, digest,
    extract::{ApiJson, ApiPath},
    internal, now, random_token,
};
use axum::{
    Json,
    extract::State,
    http::{StatusCode, header},
    response::{IntoResponse, Response},
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sqlx::{AssertSqlSafe, Sqlite, SqliteConnection, Transaction};
use std::{
    collections::{BTreeMap, HashMap},
    sync::Mutex,
    time::{Duration, Instant},
};
use url::Url;

const UNPROCESSABLE: StatusCode = StatusCode::UNPROCESSABLE_ENTITY;
use super::custom::HTML_LIMIT;
const MAX_SHOPS: i64 = 20;
const TEST_WINDOW: Duration = Duration::from_secs(10);
const TOKEN_LIFETIME: Duration = Duration::from_secs(15 * 60);
const MAX_PENDING_TESTS: usize = 256;
const NOT_FOUND: ApiError = ApiError(
    StatusCode::NOT_FOUND,
    "Diesen eigenen Key-Shop gibt es nicht.",
);

#[derive(Default)]
pub(crate) struct Tests {
    recent: Mutex<HashMap<String, Instant>>,
    passed: Mutex<HashMap<String, ([u8; 32], Instant)>>,
}

impl Tests {
    fn reserve(&self, host: &str) -> Result<(), Error> {
        let mut recent = self.recent.lock().map_err(|_| internal())?;
        let t = Instant::now();
        recent.retain(|_, started| t.duration_since(*started) < TEST_WINDOW);
        if recent.contains_key(host) || recent.len() >= MAX_PENDING_TESTS {
            return Err(Error::new(
                StatusCode::TOO_MANY_REQUESTS,
                "rate_limited",
                "Warte 10 Sekunden vor dem nächsten automatischen Test dieses Shops.",
            ));
        }
        recent.insert(host.into(), t);
        Ok(())
    }

    fn issue(&self, shop: &CustomShop) -> Result<String, Error> {
        let config = canonical_config(shop)?;
        let token = random_token().map_err(|_| internal())?;
        let mut passed = self.passed.lock().map_err(|_| internal())?;
        if passed.len() >= MAX_PENDING_TESTS
            && let Some(oldest) = passed
                .iter()
                .min_by_key(|(_, (_, t))| *t)
                .map(|(key, _)| key.clone())
        {
            passed.remove(&oldest);
        }
        passed.insert(token.clone(), (config, Instant::now()));
        Ok(token)
    }

    fn verify(&self, token: Option<&str>, shop: &CustomShop) -> Result<(), Error> {
        let config = canonical_config(shop)?;
        let mut passed = self.passed.lock().map_err(|_| internal())?;
        passed.retain(|_, (_, t)| t.elapsed() < TOKEN_LIFETIME);
        if token
            .and_then(|token| passed.get(token))
            .is_some_and(|(tested, _)| tested == &config)
        {
            return Ok(());
        }
        Err(Error::new(
            UNPROCESSABLE,
            "test_required",
            "Teste diese Shop-Einstellungen erfolgreich, bevor du sie speicherst.",
        ))
    }
}

fn canonical_config(shop: &CustomShop) -> ApiResult<[u8; 32]> {
    let config = serde_json::to_string(&shop.config).map_err(|_| internal())?;
    Ok(digest(&config))
}

pub(crate) enum Error {
    Standard(ApiError),
    Coded(StatusCode, &'static str, &'static str),
}

impl Error {
    fn new(status: StatusCode, code: &'static str, message: &'static str) -> Self {
        Self::Coded(status, code, message)
    }
}

impl IntoResponse for Error {
    fn into_response(self) -> Response {
        match self {
            Self::Standard(error) => error.into_response(),
            Self::Coded(status, code, message) => {
                let mut response =
                    (status, Json(json!({"error": message, "code": code}))).into_response();
                if status == StatusCode::TOO_MANY_REQUESTS {
                    response
                        .headers_mut()
                        .insert(header::RETRY_AFTER, header::HeaderValue::from_static("10"));
                }
                response
            }
        }
    }
}

impl From<ApiError> for Error {
    fn from(error: ApiError) -> Self {
        Self::Standard(error)
    }
}

impl From<sqlx::Error> for Error {
    fn from(error: sqlx::Error) -> Self {
        Self::Standard(error.into())
    }
}

pub(crate) async fn list(State(state): State<Shared>) -> ApiResult<Json<Vec<Value>>> {
    #[derive(Serialize)]
    struct View<'a> {
        id: &'a str,
        host: &'a str,
        assignments: i64,
        #[serde(flatten)]
        config: &'a Config,
    }

    let registry = Registry::load(&state.pool).await?;
    let assignments: HashMap<String, i64> = sqlx::query_as::<_, (String, i64)>(
        "SELECT l.source,COUNT(*) FROM offer_link l JOIN custom_shop c ON c.id=l.source GROUP BY l.source",
    )
    .fetch_all(&state.pool)
    .await?
    .into_iter()
    .collect();
    Ok(Json(
        registry
            .custom()
            .map(|shop| {
                json!(View {
                    id: &shop.id,
                    host: &shop.host,
                    assignments: assignments.get(&shop.id).copied().unwrap_or(0),
                    config: &shop.config,
                })
            })
            .collect(),
    ))
}

#[derive(Deserialize)]
pub(crate) struct SaveInput {
    #[serde(flatten)]
    config: Config,
    test_token: Option<String>,
}

fn validate(config: Config) -> Result<CustomShop, Error> {
    CustomShop::validate(config).map_err(|message| {
        if message == LINK_MISMATCH {
            bad_link()
        } else {
            ApiError(UNPROCESSABLE, message).into()
        }
    })
}

async fn check_unique(db: &mut SqliteConnection, shop: &CustomShop) -> ApiResult<()> {
    let (name_taken, host_taken): (bool, bool) = sqlx::query_as(
        "SELECT EXISTS(SELECT 1 FROM custom_shop WHERE name_key=?1 AND id!=?3),
                EXISTS(SELECT 1 FROM custom_shop WHERE host=?2 AND id!=?3)",
    )
    .bind(name_key(&shop.config.name))
    .bind(&shop.host)
    .bind(&shop.id)
    .fetch_one(db)
    .await?;
    if name_taken {
        return Err(ApiError(UNPROCESSABLE, "Diesen Shop-Namen gibt es schon."));
    }
    if host_taken {
        return Err(ApiError(
            UNPROCESSABLE,
            "Für diesen Host gibt es schon einen eigenen Key-Shop.",
        ));
    }
    Ok(())
}

async fn free_id(db: &mut SqliteConnection, name: &str) -> sqlx::Result<String> {
    let slug: String = name_key(name)
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join("-");
    let slug = if slug.is_empty() { "shop" } else { &slug };
    for count in 1.. {
        let suffix = if count == 1 {
            String::new()
        } else {
            format!("-{count}")
        };
        let stem = &slug[..slug.len().min(40_usize.saturating_sub(suffix.len()))];
        let id = format!("custom-{}{suffix}", stem.trim_end_matches('-'));
        let used: bool =
            sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM source_settings WHERE id=?)")
                .bind(&id)
                .fetch_one(&mut *db)
                .await?;
        if !used {
            return Ok(id);
        }
    }
    unreachable!()
}

pub(crate) async fn create(
    State(state): State<Shared>,
    ApiJson(input): ApiJson<SaveInput>,
) -> Result<(StatusCode, Json<Value>), Error> {
    let mut shop = validate(input.config)?;
    let mut tx = state.pool.begin_with("BEGIN IMMEDIATE").await?;
    state
        .custom_tests
        .verify(input.test_token.as_deref(), &shop)?;
    let count: i64 = sqlx::query_scalar("SELECT count(*) FROM custom_shop")
        .fetch_one(&mut *tx)
        .await?;
    if count >= MAX_SHOPS {
        return Err(ApiError(
            UNPROCESSABLE,
            "Du kannst bis zu 20 eigene Key-Shops anlegen.",
        )
        .into());
    }
    check_unique(&mut tx, &shop).await?;
    shop.id = free_id(&mut tx, &shop.config.name).await?;
    // A deleted and recreated slug starts a new revision sequence.
    let mut bytes = [0; 8];
    getrandom::fill(&mut bytes).map_err(|_| internal())?;
    shop.revision = (i64::from_le_bytes(bytes) & ((1_i64 << 62) - 1)) + 1;
    let t = now();

    sqlx::query(
        "INSERT INTO source_settings(id,kind,enabled,configured,fee_estimation_enabled,fee_basis_points,poll_interval_seconds)
         VALUES(?,'shop',1,1,0,200,28800)",
    ).bind(&shop.id).execute(&mut *tx).await?;
    sqlx::query("INSERT INTO shop_state(source) VALUES(?)")
        .bind(&shop.id)
        .execute(&mut *tx)
        .await?;
    sqlx::query("INSERT INTO custom_shop(id,name,name_key,host,example_url,mode,link_pattern,discovery,sitemap_url,search_url,purchase_country,rules,created_at,revision,browser_user_agent)
        VALUES(?,?,?,?,?,?,?,?,?,?,?,?,?,?,?)")
        .bind(&shop.id).bind(&shop.config.name).bind(name_key(&shop.config.name))
        .bind(&shop.host).bind(&shop.config.example_url).bind(shop.config.mode)
        .bind(&shop.config.link_pattern).bind(shop.config.discovery).bind(&shop.config.sitemap_url)
        .bind(&shop.config.search_url).bind(&shop.config.purchase_country).bind(serde_json::to_string(&shop.config.rules).map_err(|_| internal())?)
        .bind(t).bind(shop.revision).bind(shop.config.browser_user_agent).execute(&mut *tx).await?;
    schedule_discovery(&mut tx, &shop, t).await?;
    tx.commit().await?;
    state.heartbeat.changed();
    Ok((StatusCode::CREATED, Json(json!({"id": shop.id}))))
}

async fn schedule_discovery(
    db: &mut SqliteConnection,
    shop: &CustomShop,
    t: i64,
) -> sqlx::Result<()> {
    if shop.config.mode == Mode::Server && shop.config.discovery == Discovery::Sitemap {
        sqlx::query("INSERT INTO shop_job(source,due) VALUES(?,?)")
            .bind(&shop.id)
            .bind(t)
            .execute(&mut *db)
            .await?;
    }
    if Shop::Custom(shop).searches() {
        sqlx::query(
            "INSERT INTO shop_job(source,wish_id,due)
            SELECT ?,id,? FROM wishlist_item WHERE state!='owned'",
        )
        .bind(&shop.id)
        .bind(t)
        .execute(&mut *db)
        .await?;
    }
    Ok(())
}

#[derive(sqlx::FromRow)]
struct PreviousDiscovery {
    host: String,
    link_pattern: String,
    mode: Mode,
    discovery: Discovery,
    browser_user_agent: bool,
    sitemap_url: Option<String>,
    search_url: Option<String>,
}

pub(crate) async fn update(
    State(state): State<Shared>,
    ApiPath(id): ApiPath<String>,
    ApiJson(input): ApiJson<SaveInput>,
) -> Result<StatusCode, Error> {
    let mut shop = validate(input.config)?;
    shop.id = id;
    let mut tx = state.pool.begin_with("BEGIN IMMEDIATE").await?;
    let previous: PreviousDiscovery = sqlx::query_as(
        "SELECT host,link_pattern,mode,discovery,browser_user_agent,sitemap_url,search_url FROM custom_shop WHERE id=?",
    ).bind(&shop.id).fetch_optional(&mut *tx).await?.ok_or(NOT_FOUND)?;
    state
        .custom_tests
        .verify(input.test_token.as_deref(), &shop)?;
    check_unique(&mut tx, &shop).await?;
    let config = &shop.config;
    sqlx::query(
        "UPDATE custom_shop SET name=?,name_key=?,host=?,example_url=?,mode=?,link_pattern=?,discovery=?,
            sitemap_url=?,search_url=?,purchase_country=?,rules=?,browser_user_agent=?,revision=revision+1 WHERE id=?",
    )
    .bind(&config.name).bind(name_key(&config.name)).bind(&shop.host).bind(&config.example_url)
    .bind(config.mode).bind(&config.link_pattern).bind(config.discovery).bind(&config.sitemap_url)
    .bind(&config.search_url).bind(&config.purchase_country).bind(serde_json::to_string(&config.rules).map_err(|_| internal())?)
    .bind(config.browser_user_agent).bind(&shop.id).execute(&mut *tx).await?;

    // Completion of a worker's old claim must not overwrite data using the new configuration.
    sqlx::query("UPDATE shop_job SET lease_until=0,lease_token=NULL WHERE source=? AND lease_token IS NOT NULL")
        .bind(&shop.id).execute(&mut *tx).await?;
    let t = now();
    if previous.browser_user_agent != config.browser_user_agent {
        // Retry earlier after a denial, while preserving the normal pacing and rate-limit pause.
        sqlx::query(
            "UPDATE shop_state SET retry_at=0 WHERE source=? AND last_error='access_denied'",
        )
        .bind(&shop.id)
        .execute(&mut *tx)
        .await?;
        sqlx::query("UPDATE shop_job SET due=MIN(due,?1),failures=0 WHERE source=?2 AND last_error='access_denied'")
            .bind(t).bind(&shop.id).execute(&mut *tx).await?;
    }
    let scope_changed = previous.host != shop.host || previous.link_pattern != config.link_pattern;
    let mode_changed = previous.mode != config.mode;
    if scope_changed || mode_changed {
        recheck_links(&mut tx, &shop, t).await?;
    }
    if scope_changed
        || mode_changed
        || previous.discovery != config.discovery
        || previous.sitemap_url != config.sitemap_url
        || previous.search_url != config.search_url
    {
        sqlx::query("DELETE FROM shop_job WHERE source=? AND link_id IS NULL")
            .bind(&shop.id)
            .execute(&mut *tx)
            .await?;
        sqlx::query("DELETE FROM shop_candidate WHERE source=?")
            .bind(&shop.id)
            .execute(&mut *tx)
            .await?;
        sqlx::query("UPDATE shop_state SET next_discovery=0,retry_at=0,paced_until=0,last_error=NULL WHERE source=?")
            .bind(&shop.id).execute(&mut *tx).await?;
        schedule_discovery(&mut tx, &shop, t).await?;
    }
    tx.commit().await?;
    state.heartbeat.changed();
    Ok(StatusCode::NO_CONTENT)
}

async fn recheck_links(db: &mut SqliteConnection, shop: &CustomShop, t: i64) -> sqlx::Result<()> {
    if shop.config.mode == Mode::Browser {
        sqlx::query("DELETE FROM shop_job WHERE source=? AND link_id IS NOT NULL")
            .bind(&shop.id)
            .execute(&mut *db)
            .await?;
    }
    let links: Vec<(i64, String)> = sqlx::query_as("SELECT id,url FROM offer_link WHERE source=?")
        .bind(&shop.id)
        .fetch_all(&mut *db)
        .await?;
    for (id, url) in links {
        if shop.product_url(&url).is_none() {
            sqlx::query("UPDATE offer_link SET last_error='not_found' WHERE id=?")
                .bind(id)
                .execute(&mut *db)
                .await?;
            sqlx::query("DELETE FROM shop_job WHERE link_id=?")
                .bind(id)
                .execute(&mut *db)
                .await?;
        } else if shop.config.mode == Mode::Server {
            sqlx::query("INSERT OR IGNORE INTO shop_job(source,link_id,due) VALUES(?,?,?)")
                .bind(&shop.id)
                .bind(id)
                .bind(t)
                .execute(&mut *db)
                .await?;
        }
    }
    Ok(())
}

pub(crate) async fn remove(
    State(state): State<Shared>,
    ApiPath(id): ApiPath<String>,
) -> ApiResult<StatusCode> {
    let mut tx = state.pool.begin_with("BEGIN IMMEDIATE").await?;
    if sqlx::query("DELETE FROM custom_shop WHERE id=?")
        .bind(&id)
        .execute(&mut *tx)
        .await?
        .rows_affected()
        == 0
    {
        return Err(NOT_FOUND);
    }
    cancel_shop_alerts(&mut tx, &id).await?;
    for statement in [
        "DELETE FROM cart_item WHERE source=?",
        "DELETE FROM job_run WHERE source=?",
        "DELETE FROM offer_link_block WHERE source=?",
        "DELETE FROM shop_job WHERE source=?",
        "DELETE FROM shop_candidate WHERE source=?",
        "DELETE FROM offer_link WHERE source=?",
        "DELETE FROM shop_state WHERE source=?",
        "DELETE FROM source_settings WHERE id=?",
    ] {
        sqlx::query(statement).bind(&id).execute(&mut *tx).await?;
    }
    tx.commit().await?;
    state.heartbeat.changed();
    Ok(StatusCode::NO_CONTENT)
}

async fn cancel_shop_alerts(db: &mut SqliteConnection, id: &str) -> sqlx::Result<()> {
    // The trigger cancels open channel deliveries. Final delivery rows remain in the history.
    sqlx::query("UPDATE alert_outbox SET state='cancelled',lease_until=0 WHERE state='pending'
        AND EXISTS(SELECT 1 FROM offer_link l WHERE l.source=? AND l.wish_id=alert_outbox.wish_id AND l.url=alert_outbox.url)")
        .bind(id).execute(db).await?;
    Ok(())
}

#[derive(Deserialize)]
pub(crate) struct TestInput {
    config: Config,
    url: String,
    html: Option<String>,
}

#[derive(Serialize)]
struct Preview {
    #[serde(flatten)]
    product: Product,
    price_cents: Option<i64>,
    field_sources: BTreeMap<String, String>,
}

impl From<Parsed> for Preview {
    fn from(parsed: Parsed) -> Self {
        Self {
            price_cents: crate::pricing::min_cents(&parsed.product),
            product: parsed.product,
            field_sources: parsed.field_sources,
        }
    }
}

const LINK_MISMATCH: &str = "Der Link passt nicht zum Muster unter „Produktlinks erkennen an“.";
const NO_PRODUCT: &str = "Auf der Seite stehen keine lesbaren Produktdaten (Name und Preis). Lege unter „Erweitert“ Lese-Regeln fest.";

fn bad_link() -> Error {
    Error::new(UNPROCESSABLE, "not_a_product_link", LINK_MISMATCH)
}

fn read_error(error: ReadError) -> Error {
    match error {
        ReadError::NotEur => Error::new(
            UNPROCESSABLE,
            "not_eur",
            "Der Preis ist nicht in Euro. Stelle im Shop Euro ein und übernimm die Seite erneut.",
        ),
        ReadError::NoProductData => Error::new(UNPROCESSABLE, "no_product_data", NO_PRODUCT),
    }
}

fn fetch_error(error: ShopError) -> Error {
    match error {
        ShopError::Denied => Error::new(
            StatusCode::FORBIDDEN,
            "access_denied",
            "Der Shop sperrt automatische Abrufe (HTTP 403). Wähle die Abrufart „Über deinen Browser“.",
        ),
        ShopError::NotFound => Error::new(
            UNPROCESSABLE,
            "not_found",
            "Der Shop hat diese Produktseite nicht gefunden.",
        ),
        ShopError::Parse => read_error(ReadError::NoProductData),
        ShopError::Network | ShopError::Throttled(_) => Error::new(
            StatusCode::BAD_GATEWAY,
            error.code(),
            "Der Shop hat nicht rechtzeitig geantwortet.",
        ),
    }
}

fn html_size(html: &str) -> ApiResult<()> {
    if html.len() > HTML_LIMIT {
        return Err(ApiError(
            StatusCode::PAYLOAD_TOO_LARGE,
            "Die HTML-Datei darf höchstens 4 MiB groß sein.",
        ));
    }
    Ok(())
}

pub(crate) async fn test(
    State(state): State<Shared>,
    ApiJson(input): ApiJson<TestInput>,
) -> Result<Json<Value>, Error> {
    let shop = validate(input.config)?;
    let url = shop
        .product_url(input.url.trim())
        .filter(|url| url.as_str() == shop.config.example_url)
        .ok_or_else(bad_link)?;
    let html = if shop.config.mode == Mode::Browser {
        let html = input
            .html
            .ok_or_else(|| read_error(ReadError::NoProductData))?;
        html_size(&html)?;
        html
    } else {
        state.custom_tests.reserve(&shop.host)?;
        let mut client = PublicClient::new(Shop::Custom(&shop))
            .await
            .map_err(fetch_error)?;
        if !client.robots_allows(&url) {
            return Err(Error::new(
                UNPROCESSABLE,
                "robots_denied",
                "Die robots.txt des Shops verbietet diese Seite. KeyHunter ruft sie deshalb nicht ab.",
            ));
        }
        client
            .get(&url, HTML_LIMIT, false)
            .await
            .map_err(fetch_error)?
    };
    let product = Preview::from(shop.read(&url, &html).map_err(read_error)?);
    let test_token = state.custom_tests.issue(&shop)?;
    Ok(Json(json!({"product": product, "test_token": test_token})))
}

#[derive(Deserialize)]
pub(crate) struct CaptureInput {
    url: String,
    html: String,
    wish_id: Option<String>,
    #[serde(default)]
    preview_only: bool,
}

#[derive(Serialize, sqlx::FromRow)]
struct Assignment {
    #[serde(skip)]
    link: i64,
    wish_id: String,
    game: String,
}

async fn check_capture_shop<'a>(
    db: impl sqlx::Executor<'a, Database = Sqlite>,
    shop: &CustomShop,
) -> Result<(), Error> {
    let current: Option<(i64, bool)> = sqlx::query_as(
        "SELECT c.revision,s.enabled AND s.configured FROM custom_shop c
         JOIN source_settings s ON s.id=c.id WHERE c.id=?",
    )
    .bind(&shop.id)
    .fetch_optional(db)
    .await?;
    match current {
        Some((_, false)) => Err(Error::new(
            UNPROCESSABLE,
            "shop_disabled",
            "Schalte diesen Key-Shop zuerst unter Einstellungen › Key-Shops ein.",
        )),
        Some((revision, true)) if revision == shop.revision => Ok(()),
        _ => Err(Error::new(
            StatusCode::CONFLICT,
            "shop_changed",
            "Der Key-Shop wurde geändert. Übernimm die Seite erneut.",
        )),
    }
}

async fn capture_assignments(
    tx: &mut Transaction<'_, Sqlite>,
    source: &str,
    url: &Url,
) -> sqlx::Result<Vec<Assignment>> {
    sqlx::query_as(AssertSqlSafe(format!(
        "SELECT l.id AS link,l.wish_id,COALESCE({},'Unbekanntes Spiel') AS game
         FROM offer_link l JOIN wishlist_item w ON w.id=l.wish_id JOIN game g ON g.id=w.game_id
         LEFT JOIN catalog_game c ON c.igdb_id=g.igdb_id
         WHERE l.source=? AND l.url=? AND l.review!='rejected' AND w.state!='owned'
         ORDER BY w.created_at,l.id",
        crate::eventlog::GAME_NAME,
    )))
    .bind(source)
    .bind(url.as_str())
    .fetch_all(&mut **tx)
    .await
}

pub(crate) async fn capture(
    State(state): State<Shared>,
    ApiJson(input): ApiJson<CaptureInput>,
) -> Result<Json<Value>, Error> {
    html_size(&input.html)?;
    let registry = Registry::load(&state.pool).await?;
    let (Shop::Custom(shop), url) = registry
        .product_link(input.url.trim())
        .ok_or_else(bad_link)?
    else {
        return Err(bad_link());
    };
    check_capture_shop(&state.pool, shop).await?;
    let product = Preview::from(shop.read(&url, &input.html).map_err(read_error)?);

    let mut tx = state.pool.begin_with("BEGIN IMMEDIATE").await?;
    check_capture_shop(&mut *tx, shop).await?;
    let mut assignments = capture_assignments(&mut tx, &shop.id, &url).await?;
    let mut stored = Vec::new();
    let mut needs_wish = assignments.is_empty();
    if !input.preview_only {
        if assignments.is_empty()
            && let Some(wish) = input.wish_id.as_deref()
        {
            let item_state: Option<String> =
                sqlx::query_scalar("SELECT state FROM wishlist_item WHERE id=?")
                    .bind(wish)
                    .fetch_optional(&mut *tx)
                    .await?;
            match item_state.as_deref() {
                None => {
                    return Err(ApiError(
                        StatusCode::NOT_FOUND,
                        "Wunsch oder Angebot nicht gefunden.",
                    )
                    .into());
                }
                Some("owned") => return Err(ApiError(
                    StatusCode::CONFLICT,
                    "Dieses Spiel ist in der Bibliothek. Zuerst in die Wunschliste zurücksetzen.",
                )
                .into()),
                Some(_) => (),
            }
            crate::offers::insert_manual_link(&mut tx, Shop::Custom(shop), wish, &url)
                .await?
                .ok_or(ApiError(
                    StatusCode::CONFLICT,
                    "Dieses Produkt konnte dem Wunsch nicht zugeordnet werden.",
                ))?;
            assignments = capture_assignments(&mut tx, &shop.id, &url).await?;
            needs_wish = assignments.is_empty();
        }
        let t = now();
        for assignment in assignments {
            if crate::jobs::record_capture(
                &mut tx,
                Shop::Custom(shop),
                assignment.link,
                &product.product,
                t,
            )
            .await
            .map_err(|error| {
                tracing::error!(%error, "Could not store browser capture");
                internal()
            })? {
                stored.push(assignment);
            }
        }
    }
    tx.commit().await?;
    if !stored.is_empty() {
        state.heartbeat.changed();
    }
    Ok(Json(
        json!({"product": product, "stored": stored, "needs_wish": needs_wish}),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use sqlx::sqlite::SqlitePoolOptions;

    const PRODUCT_URL: &str = "https://shop.example/games/sample";

    fn shop(mode: Mode) -> CustomShop {
        let config = Config {
            name: "Test-Shop".into(),
            example_url: PRODUCT_URL.into(),
            mode,
            browser_user_agent: false,
            link_pattern: "/games/*".into(),
            discovery: Discovery::None,
            sitemap_url: None,
            search_url: None,
            purchase_country: "DE".into(),
            rules: Default::default(),
        };
        let mut shop = CustomShop::validate(config).unwrap();
        shop.id = "custom-test-shop".into();
        shop
    }

    #[test]
    fn successful_test_token_checks_canonical_configuration() {
        let tests = Tests::default();
        let server = shop(Mode::Server);
        let token = tests.issue(&server).ok().unwrap();
        let mut equivalent = shop(Mode::Server).config;
        equivalent.example_url.push_str("?utm_source=test");
        equivalent.name.push(' ');
        assert!(
            tests
                .verify(Some(&token), &CustomShop::validate(equivalent).unwrap())
                .is_ok()
        );
        let mut browser_identity = shop(Mode::Server);
        browser_identity.config.browser_user_agent = true;
        assert!(matches!(
            tests.verify(Some(&token), &browser_identity),
            Err(Error::Coded(UNPROCESSABLE, "test_required", _))
        ));
        assert!(matches!(
            tests.verify(Some(&token), &shop(Mode::Browser)),
            Err(Error::Coded(UNPROCESSABLE, "test_required", _))
        ));
    }

    async fn database() -> sqlx::SqlitePool {
        let pool = SqlitePoolOptions::new()
            .max_connections(1)
            .connect("sqlite::memory:")
            .await
            .unwrap();
        sqlx::migrate!("./migrations").run(&pool).await.unwrap();
        sqlx::raw_sql(
            "INSERT INTO source_settings(id,kind,enabled,fee_estimation_enabled,fee_basis_points) VALUES('custom-test-shop','shop',1,0,200);
             INSERT INTO shop_state(source) VALUES('custom-test-shop');
             INSERT INTO game(id,manual_title,manual_key,created_at) VALUES('g','Sample','sample',0);
             INSERT INTO wishlist_item(id,game_id,platform_id,created_at) VALUES('wish','g',169,0);
             INSERT INTO offer_link(id,wish_id,source,url) VALUES(10,'wish','custom-test-shop','https://shop.example/games/sample');
             INSERT INTO shop_job(source,link_id,due) VALUES('custom-test-shop',10,0);",
        ).execute(&pool).await.unwrap();
        pool
    }

    #[tokio::test]
    async fn mode_switch_rebuilds_product_schedule_without_losing_links() {
        let pool = database().await;
        let mut tx = pool.begin_with("BEGIN IMMEDIATE").await.unwrap();
        recheck_links(&mut tx, &shop(Mode::Browser), 42)
            .await
            .unwrap();
        let links: i64 =
            sqlx::query_scalar("SELECT COUNT(*) FROM offer_link WHERE source='custom-test-shop'")
                .fetch_one(&mut *tx)
                .await
                .unwrap();
        let jobs: i64 =
            sqlx::query_scalar("SELECT COUNT(*) FROM shop_job WHERE source='custom-test-shop'")
                .fetch_one(&mut *tx)
                .await
                .unwrap();
        assert_eq!((links, jobs), (1, 0));
        recheck_links(&mut tx, &shop(Mode::Server), 42)
            .await
            .unwrap();
        let due: i64 = sqlx::query_scalar("SELECT due FROM shop_job WHERE link_id=10")
            .fetch_one(&mut *tx)
            .await
            .unwrap();
        assert_eq!(due, 42);
    }

    #[tokio::test]
    async fn removing_shop_cancels_pending_delivery_and_preserves_alert_history() {
        let pool = database().await;
        sqlx::raw_sql(
            "INSERT INTO alert_rule(wish_id,mode,basis,target_cents,enabled) VALUES('wish','target','base',1000,1);
             INSERT INTO alert_outbox(id,wish_id,observed_at,due,state,url) VALUES
                (1,'wish',1,0,'pending','https://shop.example/games/sample'),
                (2,'wish',2,0,'sent','https://shop.example/games/sample'),
                (3,'wish',3,0,'pending','https://another.example/games/sample');
             INSERT INTO channel_delivery(outbox_id,channel,state,due) VALUES
                (1,'ntfy','pending',0),(1,'email','sent',0);",
        ).execute(&pool).await.unwrap();
        let mut tx = pool.begin_with("BEGIN IMMEDIATE").await.unwrap();
        cancel_shop_alerts(&mut tx, "custom-test-shop")
            .await
            .unwrap();
        let states: Vec<String> = sqlx::query_scalar("SELECT state FROM alert_outbox ORDER BY id")
            .fetch_all(&mut *tx)
            .await
            .unwrap();
        assert_eq!(states, ["cancelled", "sent", "pending"]);
        let deliveries: Vec<String> =
            sqlx::query_scalar("SELECT state FROM channel_delivery ORDER BY channel DESC")
                .fetch_all(&mut *tx)
                .await
                .unwrap();
        assert_eq!(deliveries, ["cancelled", "sent"]);
    }
}
