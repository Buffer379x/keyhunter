use async_trait::async_trait;
use axum::{
    Router,
    body::{Body, to_bytes},
    http::{Request, StatusCode},
};
use keyhunter::{
    catalog::info::GameInfo,
    catalog::provider::{CatalogError, CatalogGame, CatalogProvider, Platform, ProviderStatus},
    config::Config,
    create_app_with_catalog,
};
use serde_json::{Value, json};
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};
use tower::ServiceExt;

struct Provider {
    offline: AtomicBool,
    changed_platform: AtomicBool,
    /// The editions answer late, like a slow catalog.
    slow_editions: AtomicBool,
}
fn game(id: i64) -> CatalogGame {
    CatalogGame {
        igdb_id: id,
        name: match id {
            2 => "Example Premium",
            3 => "Example PC",
            4 => "Example DLC",
            5 => "Example Remaster",
            6 => "Example 2",
            7 => "Example Collection Bundle",
            8 => "Example: Director's Cut",
            _ => "Example",
        }
        .into(),
        slug: Some("example".into()),
        summary: None,
        first_release_date: None,
        platforms: vec![Platform {
            id: if id == 3 { 6 } else { 169 },
            name: if id == 3 { "PC" } else { "Xbox Series X|S" }.into(),
        }],
        aliases: vec!["Alternative".into()],
        cover_url: None,
        artwork_url: None,
        store_product_id: None,
        version_parent: (id == 2).then_some(1),
        edition_name: (id == 2).then_some("Premium".into()),
        kind: match id {
            2 => "edition",
            4 => "dlc",
            5 => "remaster",
            7 => "bundle",
            8 => "expanded_game",
            _ => "base_game",
        }
        .into(),
        fetched_at: 1794940000,
        info: None,
    }
}
#[async_trait]
impl CatalogProvider for Provider {
    async fn search(&self, q: &str, _platform: i64) -> Result<Vec<CatalogGame>, CatalogError> {
        if self.offline.load(Ordering::SeqCst) {
            return Err(CatalogError::Unavailable);
        }
        if q == "empty" {
            return Ok(vec![]);
        }
        Ok((1..=6).map(game).collect())
    }
    async fn game(&self, id: i64) -> Result<Option<CatalogGame>, CatalogError> {
        if self.offline.load(Ordering::SeqCst) {
            return Err(CatalogError::Unavailable);
        }
        Ok((1..=8).contains(&id).then(|| {
            let mut value = game(id);
            // Only the query of one game brings the facts of the tab "Info" (1.6.0).
            value.info = Some(GameInfo {
                genres: vec!["Adventure".into()],
                fetched_at: std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap()
                    .as_secs() as i64,
                ..GameInfo::default()
            });
            if self.changed_platform.load(Ordering::SeqCst) {
                value.platforms = vec![Platform {
                    id: 6,
                    name: "PC".into(),
                }];
            }
            value
        }))
    }
    async fn editions(&self, _parent: i64) -> Result<Vec<CatalogGame>, CatalogError> {
        if self.slow_editions.load(Ordering::SeqCst) {
            tokio::time::sleep(std::time::Duration::from_millis(400)).await;
        }
        if self.offline.load(Ordering::SeqCst) {
            return Err(CatalogError::Unavailable);
        }
        Ok((1..=6).map(game).collect())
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
        _market: &str,
        _language: &str,
    ) -> Result<Vec<Value>, CatalogError> {
        if self.offline.load(Ordering::SeqCst) {
            return Err(CatalogError::Unavailable);
        }
        Ok(store_catalog()
            .into_iter()
            .filter(|product| ids.iter().any(|id| product["ProductId"] == id.as_str()))
            .collect())
    }
    async fn store_titles(
        &self,
        _text: &str,
        _market: &str,
    ) -> Result<Vec<(String, String, String)>, CatalogError> {
        // The store's search only knows the game, the edition is no longer sold.
        Ok(vec![(
            "EXAMPLEGAME0".into(),
            "Example".into(),
            "Game".into(),
        )])
    }
}

/// The Microsoft catalog of "Example Premium" (1.7.0): the game, a season pass with a story and a costume, and a bonus
/// that is sold nowhere by itself.
fn store_catalog() -> Vec<Value> {
    let product = |id: &str, kind: &str, title: &str, price: Option<f64>, contents: &[&str]| {
        let related: Vec<Value> = if id == "EXAMPLEGAME0" {
            vec![json!({"RelatedProductId":"EXAMPLEGOLD0","RelationshipType":"Bundle"})]
        } else {
            vec![]
        };
        let bundled: Vec<Value> = contents.iter().map(|id| json!({"BigId":id})).collect();
        let sale: Vec<Value> = price
            .iter()
            .map(|price| json!({"Actions":["Purchase"],"Conditions":{},
                "OrderManagementData":{"Price":{"ListPrice":price,"MSRP":price,"CurrencyCode":"EUR"}}}))
            .collect();
        json!({"ProductId":id,"ProductType":kind,"Properties":{"XboxConsoleGenCompatible":["ConsoleGen9"]},
            "LocalizedProperties":[{"ProductTitle":title,"ShortDescription":format!("{title} description")}],
            "MarketProperties":[{"RelatedProducts":related}],
            "DisplaySkuAvailabilities":[{"Sku":{"SkuId":"0010","SkuType":"full","Properties":{"IsTrial":false,
                "IsBundle":!contents.is_empty(),"BundledSkus":bundled}},"Availabilities":sale}]})
    };
    vec![
        product("EXAMPLEGAME0", "Game", "Example", Some(13.99), &[]),
        product(
            "EXAMPLEGOLD0",
            "Game",
            "Example Premium",
            None,
            &["EXAMPLEGAME0", "EXAMPLEPASS0", "EXAMPLEBOWL0"],
        ),
        product(
            "EXAMPLEPASS0",
            "Durable",
            "Example Season Pass",
            Some(12.49),
            &["EXAMPLESTORY", "EXAMPLESKIN0"],
        ),
        product(
            "EXAMPLESTORY",
            "Durable",
            "Example: The Lost Story",
            Some(9.99),
            &[],
        ),
        product("EXAMPLESKIN0", "Durable", "Knight Costume", None, &[]),
        product("EXAMPLEBOWL0", "Durable", "Blue Bowl", None, &[]),
    ]
}

struct Fixture {
    _dir: tempfile::TempDir,
    config: Config,
    app: Router,
    provider: Arc<Provider>,
    cookie: String,
    csrf: String,
}
impl Fixture {
    async fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let frontend = dir.path().join("frontend");
        std::fs::create_dir(&frontend).unwrap();
        std::fs::write(frontend.join("index.html"), "<title>fixture</title>").unwrap();
        let config = Config {
            bind: "127.0.0.1:3000".parse().unwrap(),
            origin: Some("http://localhost:3000".into()),
            data_dir: dir.path().join("data"),
            frontend_dir: frontend,
            bootstrap_file: None,
            allow_insecure_http: true,
            trusted_proxies: vec![],
        };
        let provider = Arc::new(Provider {
            offline: AtomicBool::new(false),
            changed_platform: AtomicBool::new(false),
            slow_editions: AtomicBool::new(false),
        });
        let app = create_app_with_catalog(config.clone(), provider.clone())
            .await
            .unwrap();
        let token = std::fs::read_to_string(config.data_dir.join("bootstrap-token")).unwrap();
        let (_, session, cookie) = request(
            &app,
            "POST",
            "/api/v1/setup",
            json!({"token":token,"password":"catalog test passphrase"}),
            None,
            None,
        )
        .await;
        Self {
            _dir: dir,
            config,
            app,
            provider,
            cookie: cookie.unwrap().split(';').next().unwrap().into(),
            csrf: session["csrf_token"].as_str().unwrap().into(),
        }
    }
    async fn call(&self, method: &str, path: &str, body: Value) -> (StatusCode, Value) {
        let (s, v, _) = request(
            &self.app,
            method,
            path,
            body,
            Some(&self.cookie),
            Some(&self.csrf),
        )
        .await;
        (s, v)
    }
}
async fn request(
    app: &Router,
    method: &str,
    path: &str,
    body: Value,
    cookie: Option<&str>,
    csrf: Option<&str>,
) -> (StatusCode, Value, Option<String>) {
    let mut req = Request::builder()
        .method(method)
        .uri(path)
        .header("Origin", "http://localhost:3000")
        .header("Content-Type", "application/json");
    if let Some(c) = cookie {
        req = req.header("Cookie", c)
    }
    if let Some(c) = csrf {
        req = req.header("X-CSRF-Token", c)
    }
    let res = app
        .clone()
        .oneshot(
            req.body(if body.is_null() {
                Body::empty()
            } else {
                Body::from(body.to_string())
            })
            .unwrap(),
        )
        .await
        .unwrap();
    let status = res.status();
    let cookie = res
        .headers()
        .get("Set-Cookie")
        .map(|v| v.to_str().unwrap().into());
    let bytes = to_bytes(res.into_body(), 1024 * 1024).await.unwrap();
    (
        status,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
        cookie,
    )
}

#[tokio::test]
async fn switched_off_shops_cannot_receive_manual_product_jobs() {
    let f = Fixture::new().await;
    let (_, saved) = f
        .call(
            "POST",
            "/api/v1/wishlist",
            json!({"igdb_id":1,"platform_id":169}),
        )
        .await;
    let id = saved["item"]["id"].as_str().unwrap();
    // Driffle is listed (0.7.4) but switched off in the fixture.
    let (_, settings) = f.call("GET", "/api/v1/settings", Value::Null).await;
    let driffle = settings["sources"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["id"] == "driffle")
        .unwrap();
    assert_eq!(
        (&driffle["configured"], &driffle["enabled"]),
        (&json!(true), &json!(false))
    );
    let status = f
        .call(
            "POST",
            &format!("/api/v1/wishlist/{id}/offers"),
            json!({"url":"https://driffle.com/de/example-xbox-live-digital-key-p1"}),
        )
        .await
        .0;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
}

#[tokio::test]
async fn preferred_and_global_history_follow_the_actual_lowest_country_and_withdrawals() {
    let f = Fixture::new().await;
    let (_, saved) = f
        .call(
            "POST",
            "/api/v1/wishlist",
            json!({"igdb_id":1,"platform_id":169}),
        )
        .await;
    let id = saved["item"]["id"].as_str().unwrap();
    let (_, mut settings) = f.call("GET", "/api/v1/settings", Value::Null).await;
    settings["target_country"] = json!("DE");
    f.call("PUT", "/api/v1/settings", settings).await;
    let pool = sqlx::sqlite::SqlitePoolOptions::new()
        .max_connections(1)
        .connect_with(
            sqlx::sqlite::SqliteConnectOptions::new()
                .filename(f.config.data_dir.join("keyhunter.db")),
        )
        .await
        .unwrap();
    let t = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs() as i64;
    let mut global_id = 0;
    let mut global_fingerprint = String::new();
    for (region, cents, at, activation) in [
        ("India", 1000, t - 600, "unknown"),
        ("Global", 900, t - 300, "confirmed"),
    ] {
        let quotes = json!([{"id":region,"cents":cents,"seller":null}]);
        let product = json!({"id":region,"name":"Example","title":"Example","platform_ids":[169],"key_game":true,"region":region,"allowed":if region=="Global"{vec!["DE"]}else{vec![]},"blocked":[],"purchase_country":"DE","offers":quotes,"availability":"in_stock"});
        let link:i64=sqlx::query_scalar("INSERT INTO offer_link(wish_id,source,url,latest,observed_at) VALUES(?,'eneba',?,?,?) RETURNING id")
            .bind(id).bind(format!("https://www.eneba.com/de/xbox-example-xbox-live-key-{}",region.to_lowercase())).bind(product.to_string()).bind(at).fetch_one(&pool).await.unwrap();
        assert_eq!(
            f.call(
                "PUT",
                &format!("/api/v1/wishlist/{id}/offers/{link}"),
                json!({"decision":"confirmed"})
            )
            .await
            .0,
            StatusCode::NO_CONTENT
        );
        let fingerprint: String =
            sqlx::query_scalar("SELECT fingerprint FROM offer_link WHERE id=?")
                .bind(link)
                .fetch_one(&pool)
                .await
                .unwrap();
        sqlx::query("INSERT INTO price_observation(link_id,product_id,observed_at,market,fingerprint,offers,activation,availability) VALUES(?,?,?,'DE',?,?,?,'in_stock')")
            .bind(link).bind(region).bind(at).bind(&fingerprint).bind(quotes.to_string()).bind(activation).execute(&pool).await.unwrap();
        if region == "Global" {
            global_id = link;
            global_fingerprint = fingerprint;
        }
    }
    // Current badge scope remains independent from the selected history scope.
    let (_, badges) = f
        .call("GET", "/api/v1/wishlist/price-badges", Value::Null)
        .await;
    assert_eq!(badges[id]["cents"], 900);
    // 1.3.1: the target country is cheapest, the cheapest offer with VPN (India) costs 1,00 € more.
    assert_eq!(badges[id]["world"]["cents"], 900);
    assert_eq!(badges[id]["vpn_cents"], 1000);
    sqlx::query("UPDATE offer_link SET latest=json_set(latest,'$.offers[0].cents',500) WHERE json_extract(latest,'$.region')='India'").execute(&pool).await.unwrap();
    let (_, mut settings) = f.call("GET", "/api/v1/settings", Value::Null).await;
    // The target-country price stays, the cheaper region appears as the world comparison (0.6.1). A cached older
    // frontend that still sends the retired price scope changes nothing (CODE-05).
    settings["wishlist_price_scope"] = json!("all");
    assert_eq!(
        f.call("PUT", "/api/v1/settings", settings).await.0,
        StatusCode::OK
    );
    let (_, badges) = f
        .call("GET", "/api/v1/wishlist/price-badges", Value::Null)
        .await;
    assert_eq!(badges[id]["cents"], 900);
    assert_eq!(badges[id]["world"]["cents"], 500);
    assert_eq!(badges[id]["vpn_cents"], 500);
    sqlx::query("UPDATE offer_link SET latest=json_set(latest,'$.offers[0].cents',1000) WHERE json_extract(latest,'$.region')='India'").execute(&pool).await.unwrap();
    let path = format!("/api/v1/wishlist/{id}/offers");
    let (_, view) = f.call("GET", &path, Value::Null).await;
    assert_eq!(
        view["histories"]["all"]
            .as_array()
            .unwrap()
            .iter()
            .map(|p| p["base_cents"].as_i64().unwrap())
            .collect::<Vec<_>>(),
        vec![1000, 900]
    );
    assert_eq!(view["histories"]["all"][0]["region"], "India");
    assert_eq!(view["histories"]["preferred"].as_array().unwrap().len(), 1);
    sqlx::query("INSERT INTO price_observation(link_id,product_id,observed_at,market,fingerprint,offers,activation,availability) VALUES(?,'Global',?,'DE',?,'[]','confirmed','sold_out')")
        .bind(global_id).bind(t).bind(global_fingerprint).execute(&pool).await.unwrap();
    let (_, view) = f.call("GET", &path, Value::Null).await;
    assert_eq!(
        view["histories"]["all"].as_array().unwrap().last().unwrap()["base_cents"],
        1000
    );
    assert!(
        view["histories"]["preferred"]
            .as_array()
            .unwrap()
            .last()
            .unwrap()["base_cents"]
            .is_null()
    );
    // 1.4.0, Preisradar: the same history as spans. The target price (Global) held until it sold out; any region
    // started with India and had Global's lower price in between.
    let (status, radar) = f
        .call("GET", &format!("/api/v1/radar?id={id}"), Value::Null)
        .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(radar["days"], 90);
    assert_eq!(radar["target_country"], "DE");
    let spans = |scope: &str| {
        radar["items"][id][scope]
            .as_array()
            .unwrap()
            .iter()
            .map(|s| {
                (
                    s[0].as_i64().unwrap(),
                    s[1].as_i64().unwrap(),
                    s[2].as_i64().unwrap(),
                )
            })
            .collect::<Vec<_>>()
    };
    assert_eq!(spans("home"), vec![(t - 300, t, 900)]);
    assert_eq!(
        spans("world")[..2],
        [(t - 600, t - 300, 1000), (t - 300, t, 900)]
    );
    // The current prices are the badge's (review of 1.4.0: the same offers as the wishlist and the game page), whatever
    // the spans say; here the links' latest prices, which this test leaves unchanged.
    let (_, badges) = f
        .call("GET", "/api/v1/wishlist/price-badges", Value::Null)
        .await;
    assert_eq!(radar["items"][id]["current"]["home"], badges[id]["cents"]);
    assert_eq!(
        radar["items"][id]["current"]["world"],
        badges[id]["world"]["cents"]
    );
    // 1.6.0: a year for the sale pattern of the game page, only together with an id.
    let (_, year) = f
        .call(
            "GET",
            &format!("/api/v1/radar?id={id}&history=year"),
            Value::Null,
        )
        .await;
    assert_eq!(year["days"], 365);
    assert_eq!(year["items"][id]["home"], radar["items"][id]["home"]);
    let (_, all) = f
        .call("GET", "/api/v1/radar?history=year", Value::Null)
        .await;
    assert_eq!(all["days"], 90);
    // Without an id every wished game, and nothing that is not on the wishlist.
    let (_, all) = f.call("GET", "/api/v1/radar", Value::Null).await;
    assert_eq!(all["items"].as_object().unwrap().len(), 1);
}

#[tokio::test]
async fn edition_comparison_returns_content_status_without_requiring_prices_or_a_wish() {
    let f = Fixture::new().await;
    let (status, comparison) = f
        .call(
            "GET",
            "/api/v1/catalog/games/1/edition-comparison?platform=169",
            Value::Null,
        )
        .await;
    assert_eq!(status, StatusCode::OK);
    assert!(
        comparison["editions"]
            .as_array()
            .unwrap()
            .iter()
            .any(|e| e["igdb_id"] == 1)
    );
    assert!(comparison.get("prices").is_none());
    assert_eq!(
        f.call("GET", "/api/v1/wishlist", Value::Null).await.1,
        json!([])
    );
}

#[tokio::test]
async fn shops_are_always_listed_and_keep_configured_intervals() {
    let f = Fixture::new().await;
    let (_, mut settings) = f.call("GET", "/api/v1/settings", Value::Null).await;
    let eneba = settings["sources"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["id"] == "eneba")
        .unwrap();
    assert_eq!(eneba["poll_interval_seconds"], 28800);
    // The registration endpoints are gone (0.7.4); every shop reader is listed and switched by "Aktiv".
    for (method, path) in [
        ("POST", "/api/v1/settings/shops"),
        ("DELETE", "/api/v1/settings/shops/driffle"),
        ("GET", "/api/v1/settings/shop-readers"),
    ] {
        assert_ne!(
            f.call(method, path, json!({"url":"https://driffle.com"}))
                .await
                .0,
            StatusCode::OK
        );
    }
    let source = settings["sources"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find(|s| s["id"] == "driffle")
        .unwrap();
    assert_eq!(source["configured"], true);
    source["enabled"] = json!(true);
    // A client cannot take a shop off the list any more.
    source["configured"] = json!(false);
    source["poll_interval_seconds"] = json!(3600);
    let (_, wish) = f
        .call(
            "POST",
            "/api/v1/wishlist",
            json!({"igdb_id":1,"platform_id":169}),
        )
        .await;
    let pool = sqlx::sqlite::SqlitePoolOptions::new()
        .max_connections(1)
        .connect_with(
            sqlx::sqlite::SqliteConnectOptions::new()
                .filename(f.config.data_dir.join("keyhunter.db")),
        )
        .await
        .unwrap();
    let observed = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs() as i64
        - 60;
    let link:i64=sqlx::query_scalar("INSERT INTO offer_link(wish_id,source,url,observed_at) VALUES(?,'driffle','https://driffle.com/de/example-xbox-live-digital-key-p1',?) RETURNING id")
        .bind(wish["item"]["id"].as_str().unwrap()).bind(observed).fetch_one(&pool).await.unwrap();
    sqlx::query("INSERT INTO shop_job(source,link_id,due) VALUES('driffle',?,?)")
        .bind(link)
        .bind(observed + 28800)
        .execute(&pool)
        .await
        .unwrap();
    assert_eq!(
        f.call("PUT", "/api/v1/settings", settings.clone()).await.0,
        StatusCode::OK
    );
    assert_eq!(
        sqlx::query_scalar::<_, i64>("SELECT due FROM shop_job WHERE link_id=?")
            .bind(link)
            .fetch_one(&pool)
            .await
            .unwrap(),
        observed + 3600
    );
    let (_, saved) = f.call("GET", "/api/v1/settings", Value::Null).await;
    let driffle = saved["sources"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["id"] == "driffle")
        .unwrap();
    assert_eq!(
        (&driffle["configured"], &driffle["enabled"]),
        (&json!(true), &json!(true))
    );

    settings["sources"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find(|s| s["id"] == "driffle")
        .unwrap()["poll_interval_seconds"] = json!(1);
    assert_eq!(
        f.call("PUT", "/api/v1/settings", settings).await.0,
        StatusCode::BAD_REQUEST
    );
}

#[tokio::test]
async fn edition_preview_never_changes_the_saved_wishlist_and_can_be_added_explicitly() {
    let f = Fixture::new().await;
    let (_, saved) = f
        .call(
            "POST",
            "/api/v1/wishlist",
            json!({"igdb_id":1,"platform_id":169}),
        )
        .await;
    let id = saved["item"]["id"].as_str().unwrap();
    let path = format!("/api/v1/wishlist/{id}/preview");
    let (status, preview) = f.call("POST", &path, json!({"igdb_id":2})).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(preview["item"]["game"]["igdb_id"], 2);
    assert_ne!(preview["item"]["id"], saved["item"]["id"]);
    let (_, rows) = f.call("GET", "/api/v1/wishlist", Value::Null).await;
    assert_eq!(rows, json!([saved["item"].clone()]));
    assert_eq!(
        f.call("POST", &path, json!({"igdb_id":6})).await.0,
        StatusCode::UNPROCESSABLE_ENTITY
    );
    let (status, added) = f
        .call(
            "POST",
            "/api/v1/wishlist",
            json!({"igdb_id":2,"platform_id":169}),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED);
    assert_eq!(added["item"]["id"], preview["item"]["id"]);
    let (_, rows) = f.call("GET", "/api/v1/wishlist", Value::Null).await;
    assert_eq!(rows.as_array().unwrap().len(), 2);
}

#[tokio::test]
/// 0.9.0: the wishlist has no limit any more; the former 100-slot scenario now promotes the edition at once.
async fn a_wishlist_with_100_items_can_preview_and_promote_editions_without_a_limit() {
    let f = Fixture::new().await;
    let (_, saved) = f
        .call(
            "POST",
            "/api/v1/wishlist",
            json!({"igdb_id":1,"platform_id":169}),
        )
        .await;
    let id = saved["item"]["id"].as_str().unwrap();
    for i in 0..99 {
        let (status, _) = f
            .call(
                "POST",
                "/api/v1/wishlist",
                json!({"manual_title":format!("Capacity game {i}"),"platform_id":169}),
            )
            .await;
        assert_eq!(status, StatusCode::CREATED);
    }
    assert_eq!(
        f.call(
            "POST",
            &format!("/api/v1/wishlist/{id}/preview"),
            json!({"igdb_id":2})
        )
        .await
        .0,
        StatusCode::OK
    );
    let (_, list) = f.call("GET", "/api/v1/wishlist", Value::Null).await;
    assert_eq!(list.as_array().unwrap().len(), 100);
    assert_eq!(
        f.call(
            "POST",
            "/api/v1/wishlist",
            json!({"igdb_id":2,"platform_id":169})
        )
        .await
        .0,
        StatusCode::CREATED
    );
}

#[tokio::test]
async fn regional_discovery_preserves_all_countries_and_leaves_room_for_manual_links() {
    let f = Fixture::new().await;
    let (_, result) = f
        .call(
            "POST",
            "/api/v1/wishlist",
            json!({"igdb_id":1,"platform_id":169}),
        )
        .await;
    let id = result["item"]["id"].as_str().unwrap();
    let pool = sqlx::sqlite::SqlitePoolOptions::new()
        .max_connections(1)
        .connect_with(
            sqlx::sqlite::SqliteConnectOptions::new()
                .filename(f.config.data_dir.join("keyhunter.db")),
        )
        .await
        .unwrap();
    for i in 0..21 {
        let region = ["Germany", "Global", "Europe", "United States", "Argentina"][i % 5];
        let product = json!({"id":format!("fixture{i}"),"name":"Example","title":"Example","platform_ids":[169],
            "key_game":true,"region":region,"allowed":[],"blocked":[],"purchase_country":"DE",
            "offers":[{"id":format!("quote{i}"),"cents":1000+i,"seller":null}],"availability":"in_stock"});
        sqlx::query("INSERT INTO offer_link(wish_id,source,url,latest,auto_discovered) VALUES(?,'eneba',?,?,1)")
            .bind(id).bind(format!("https://www.eneba.com/de/xbox-example-xbox-live-key-country-{i}"))
            .bind(product.to_string()).execute(&pool).await.unwrap();
    }
    let path = format!("/api/v1/wishlist/{id}/offers");
    for country in ["DE", "US"] {
        let (_, mut settings) = f.call("GET", "/api/v1/settings", Value::Null).await;
        settings["target_country"] = json!(country);
        assert_eq!(
            f.call("PUT", "/api/v1/settings", settings).await.0,
            StatusCode::OK
        );
        let (status, offers) = f.call("GET", &path, Value::Null).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(offers["links"].as_array().unwrap().len(), 21);
        assert_eq!(
            offers["links"]
                .as_array()
                .unwrap()
                .iter()
                .map(|l| l["quotes"].as_array().unwrap().len())
                .sum::<usize>(),
            21
        );
        assert_eq!(offers["target_country"], country);
    }
    assert_eq!(
        f.call(
            "POST",
            &path,
            json!({"url":"https://www.eneba.com/de/xbox-example-xbox-live-key-japan"})
        )
        .await
        .0,
        StatusCode::ACCEPTED
    );
}

#[tokio::test]
async fn catalog_errors_do_not_become_empty_results_and_fresh_cache_works_offline() {
    let f = Fixture::new().await;
    let (status, _, _) = request(
        &f.app,
        "GET",
        "/api/v1/catalog/search?q=Example",
        Value::Null,
        None,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    let (status, result) = f
        .call("GET", "/api/v1/catalog/search?q=Example", Value::Null)
        .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(result["games"].as_array().unwrap().len(), 5);
    assert_eq!(result["cached"], false);
    assert!(
        !result["games"]
            .as_array()
            .unwrap()
            .iter()
            .any(|g| g["igdb_id"] == 3)
    );
    let (_, empty) = f
        .call("GET", "/api/v1/catalog/search?q=empty", Value::Null)
        .await;
    assert_eq!(empty["games"], json!([]));
    // An IGDB ID puts that game first (once), next to the normal text results; an ID of another platform or an
    // unknown ID changes nothing.
    let ids = |result: &Value| -> Vec<i64> {
        result["games"]
            .as_array()
            .unwrap()
            .iter()
            .map(|g| g["igdb_id"].as_i64().unwrap())
            .collect()
    };
    let (status, by_id) = f
        .call("GET", "/api/v1/catalog/search?q=%235", Value::Null)
        .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(ids(&by_id), vec![5, 1, 2, 4, 6]);
    let (_, prefixed) = f
        .call("GET", "/api/v1/catalog/search?q=igdb%3A6", Value::Null)
        .await;
    assert_eq!(ids(&prefixed)[0], 6);
    let (_, pc) = f
        .call("GET", "/api/v1/catalog/search?q=igdb%3A3", Value::Null)
        .await;
    assert_eq!(ids(&pc), vec![1, 2, 4, 5, 6]);
    let (status, unknown) = f
        .call("GET", "/api/v1/catalog/search?q=%2399", Value::Null)
        .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(ids(&unknown), vec![1, 2, 4, 5, 6]);
    f.provider.offline.store(true, Ordering::SeqCst);
    let (status, cached) = f
        .call("GET", "/api/v1/catalog/search?q=Example", Value::Null)
        .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(cached["cached"], true);
    assert_eq!(
        f.call("GET", "/api/v1/catalog/search?q=new-query", Value::Null)
            .await
            .0,
        StatusCode::SERVICE_UNAVAILABLE
    );
    assert_eq!(
        f.call("GET", "/api/v1/catalog/search?q=x", Value::Null)
            .await
            .0,
        StatusCode::BAD_REQUEST
    );
}

#[tokio::test]
async fn edition_ids_are_distinct_duplicates_are_idempotent_and_wishlist_survives_restart() {
    let f = Fixture::new().await;
    let (status, first) = f
        .call(
            "POST",
            "/api/v1/wishlist",
            json!({"igdb_id":1,"platform_id":169}),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED);
    let (status, duplicate) = f
        .call(
            "POST",
            "/api/v1/wishlist",
            json!({"igdb_id":1,"platform_id":169}),
        )
        .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(duplicate["created"], false);
    assert_eq!(first["item"]["id"], duplicate["item"]["id"]);
    assert_eq!(
        f.call(
            "POST",
            "/api/v1/wishlist",
            json!({"igdb_id":2,"platform_id":169})
        )
        .await
        .0,
        StatusCode::CREATED
    );
    let restarted = create_app_with_catalog(f.config.clone(), f.provider.clone())
        .await
        .unwrap();
    f.provider.offline.store(true, Ordering::SeqCst);
    let (status, items, _) = request(
        &restarted,
        "GET",
        "/api/v1/wishlist",
        Value::Null,
        Some(&f.cookie),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(items.as_array().unwrap().len(), 2);
    assert_ne!(items[0]["game_id"], items[1]["game_id"]);
    let id = first["item"]["id"].as_str().unwrap();
    assert_eq!(
        request(
            &restarted,
            "DELETE",
            &format!("/api/v1/wishlist/{id}"),
            Value::Null,
            Some(&f.cookie),
            None
        )
        .await
        .0,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        request(
            &restarted,
            "DELETE",
            &format!("/api/v1/wishlist/{id}"),
            Value::Null,
            Some(&f.cookie),
            Some(&f.csrf)
        )
        .await
        .0,
        StatusCode::NO_CONTENT
    );
    let (_, items, _) = request(
        &restarted,
        "GET",
        "/api/v1/wishlist",
        Value::Null,
        Some(&f.cookie),
        None,
    )
    .await;
    assert_eq!(items.as_array().unwrap().len(), 1);
}

#[tokio::test]
async fn pc_and_wrong_release_platform_cannot_be_saved_as_xbox_game_but_a_dlc_can() {
    let f = Fixture::new().await;
    for (id, platform) in [(3, 169), (1, 49)] {
        assert_eq!(
            f.call(
                "POST",
                "/api/v1/wishlist",
                json!({"igdb_id":id,"platform_id":platform})
            )
            .await
            .0,
            StatusCode::UNPROCESSABLE_ENTITY
        );
    }
    assert_eq!(
        f.call("GET", "/api/v1/wishlist", Value::Null).await.1,
        json!([])
    );
    // A bundle sold as one key (1.1.1) is saved like a game.
    for id in [5, 6, 7] {
        assert_eq!(
            f.call(
                "POST",
                "/api/v1/wishlist",
                json!({"igdb_id":id,"platform_id":169})
            )
            .await
            .0,
            StatusCode::CREATED
        );
    }
    let (_, items) = f.call("GET", "/api/v1/wishlist", Value::Null).await;
    assert_ne!(items[0]["game_id"], items[1]["game_id"]);
    let bundle = items
        .as_array()
        .unwrap()
        .iter()
        .find(|i| i["game"]["kind"] == "bundle")
        .unwrap();
    assert_eq!(bundle["verification"], "catalog");
    // An expanded game (1.1.1) cached as an unknown product type before the update is asked for again and saved.
    let pool = sqlx::SqlitePool::connect_with(
        sqlx::sqlite::SqliteConnectOptions::new().filename(f.config.data_dir.join("keyhunter.db")),
    )
    .await
    .unwrap();
    let mut stale = serde_json::to_value(game(8)).unwrap();
    stale["kind"] = json!("unknown");
    sqlx::query("INSERT INTO catalog_game (igdb_id, payload, fetched_at) VALUES (8, ?, strftime('%s','now'))")
        .bind(stale.to_string())
        .execute(&pool)
        .await
        .unwrap();
    assert_eq!(
        f.call(
            "POST",
            "/api/v1/wishlist",
            json!({"igdb_id":8,"platform_id":169})
        )
        .await
        .0,
        StatusCode::CREATED
    );
    // 1.1.6: an add-on can be wished; it is matched against the add-on keys of the shops.
    let (status, item) = f
        .call(
            "POST",
            "/api/v1/wishlist",
            json!({"igdb_id":4,"platform_id":169}),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED);
    assert_eq!(item["item"]["game"]["kind"], "dlc");
}

#[tokio::test]
async fn manual_titles_remain_unverified_and_duplicate_normalized_titles_do_not_multiply() {
    let f = Fixture::new().await;
    f.provider.offline.store(true, Ordering::SeqCst);
    let (status, item) = f
        .call(
            "POST",
            "/api/v1/wishlist",
            json!({"manual_title":"  Unknown Game  ","platform_id":169}),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED);
    assert_eq!(item["item"]["verification"], "manual_unverified");
    assert!(item["item"]["game"].is_null());
    let (_, duplicate) = f
        .call(
            "POST",
            "/api/v1/wishlist",
            json!({"manual_title":"unknown  game","platform_id":169}),
        )
        .await;
    assert_eq!(duplicate["created"], false);
    assert_eq!(
        f.call(
            "POST",
            "/api/v1/wishlist",
            json!({"manual_title":"Unknown","igdb_id":1,"platform_id":169})
        )
        .await
        .0,
        StatusCode::BAD_REQUEST
    );
}

#[tokio::test]
/// 0.9.0: past 100 items both concurrent additions are saved, and an existing item still returns OK.
async fn more_than_hundred_items_are_saved_concurrently_and_existing_items_still_return() {
    let f = Fixture::new().await;
    for i in 0..99 {
        assert_eq!(
            f.call(
                "POST",
                "/api/v1/wishlist",
                json!({"manual_title":format!("Manual {i}"),"platform_id":169})
            )
            .await
            .0,
            StatusCode::CREATED
        );
    }
    let (a, b) = tokio::join!(
        f.call(
            "POST",
            "/api/v1/wishlist",
            json!({"manual_title":"Last Alpha","platform_id":169})
        ),
        f.call(
            "POST",
            "/api/v1/wishlist",
            json!({"manual_title":"Last Beta","platform_id":169})
        )
    );
    let mut statuses = [a.0.as_u16(), b.0.as_u16()];
    statuses.sort();
    assert_eq!(statuses, [201, 201]);
    assert_eq!(
        f.call(
            "POST",
            "/api/v1/wishlist",
            json!({"manual_title":"Manual 0","platform_id":169})
        )
        .await
        .0,
        StatusCode::OK
    );
    assert_eq!(
        f.call("GET", "/api/v1/wishlist", Value::Null)
            .await
            .1
            .as_array()
            .unwrap()
            .len(),
        101
    );
}

#[tokio::test]
async fn changed_provider_platform_marks_saved_selection_for_review() {
    let f = Fixture::new().await;
    assert_eq!(
        f.call(
            "POST",
            "/api/v1/wishlist",
            json!({"igdb_id":1,"platform_id":169})
        )
        .await
        .0,
        StatusCode::CREATED
    );
    f.provider.changed_platform.store(true, Ordering::SeqCst);
    let pool = sqlx::SqlitePool::connect_with(
        sqlx::sqlite::SqliteConnectOptions::new().filename(f.config.data_dir.join("keyhunter.db")),
    )
    .await
    .unwrap();
    sqlx::query("UPDATE catalog_game SET fetched_at = 0")
        .execute(&pool)
        .await
        .unwrap();
    assert_eq!(
        f.call("GET", "/api/v1/catalog/games/1?platform=169", Value::Null)
            .await
            .0,
        StatusCode::UNPROCESSABLE_ENTITY
    );
    let (_, items) = f.call("GET", "/api/v1/wishlist", Value::Null).await;
    assert_eq!(items[0]["verification"], "needs_review");
}

#[tokio::test]
async fn library_moves_preserve_identity_and_require_confirmation() {
    let f = Fixture::new().await;
    let (_, saved) = f
        .call(
            "POST",
            "/api/v1/wishlist",
            json!({"igdb_id":1,"platform_id":169}),
        )
        .await;
    let id = saved["item"]["id"].as_str().unwrap();
    let pool = sqlx::SqlitePool::connect_with(
        sqlx::sqlite::SqliteConnectOptions::new().filename(f.config.data_dir.join("keyhunter.db")),
    )
    .await
    .unwrap();
    let link:i64=sqlx::query_scalar("INSERT INTO offer_link(wish_id,source,url) VALUES(?,'eneba','https://www.eneba.com/test') RETURNING id").bind(id).fetch_one(&pool).await.unwrap();
    sqlx::query("INSERT INTO price_observation(link_id,product_id,observed_at,market,fingerprint,offers,activation,availability) VALUES(?,'fixture',1,'DE','test','[]','confirmed','in_stock')").bind(link).execute(&pool).await.unwrap();
    sqlx::query("INSERT INTO alert_rule(wish_id,mode,basis,enabled) VALUES(?,'low','base',1)")
        .bind(id)
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("INSERT INTO alert_outbox(wish_id,observed_at,due) VALUES(?,1,1)")
        .bind(id)
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("INSERT INTO shop_job(source,link_id,due,lease_until,lease_token) VALUES('eneba',?,0,9999999999,'inflight')").bind(link).execute(&pool).await.unwrap();
    assert_eq!(
        f.call(
            "POST",
            &format!("/api/v1/wishlist/{id}/purchase"),
            json!({})
        )
        .await
        .0,
        StatusCode::NO_CONTENT
    );
    assert_eq!(
        f.call("GET", "/api/v1/wishlist", Value::Null).await.1,
        json!([])
    );
    assert_eq!(
        f.call("GET", "/api/v1/wishlist/price-badges", Value::Null)
            .await
            .1,
        json!({}),
        "library items have no badge and no current price"
    );
    let (_, owned) = f.call("GET", "/api/v1/library", Value::Null).await;
    assert_eq!(owned[0]["id"], id);
    assert!(
        !sqlx::query_scalar::<_, bool>("SELECT enabled FROM alert_rule WHERE wish_id=?")
            .bind(id)
            .fetch_one(&pool)
            .await
            .unwrap()
    );
    assert_eq!(
        sqlx::query_scalar::<_, String>("SELECT state FROM alert_outbox WHERE wish_id=?")
            .bind(id)
            .fetch_one(&pool)
            .await
            .unwrap(),
        "cancelled"
    );
    assert_eq!(
        sqlx::query_scalar::<_, i64>("SELECT lease_until FROM shop_job WHERE link_id=?")
            .bind(link)
            .fetch_one(&pool)
            .await
            .unwrap(),
        0
    );
    assert_eq!(
        f.call(
            "POST",
            &format!("/api/v1/wishlist/{id}/offers/refresh"),
            json!({})
        )
        .await
        .0,
        StatusCode::CONFLICT
    );
    let restore = format!("/api/v1/library/{id}/restore");
    assert_eq!(
        f.call("POST", &restore, json!({"confirm":false})).await.0,
        StatusCode::CONFLICT
    );
    let (s, warning) = f
        .call(
            "POST",
            "/api/v1/wishlist",
            json!({"igdb_id":1,"platform_id":169}),
        )
        .await;
    assert_eq!(s, StatusCode::CONFLICT);
    assert_eq!(warning["code"], "owned_game");
    let (s, warning) = f
        .call(
            "POST",
            "/api/v1/wishlist",
            json!({"igdb_id":2,"platform_id":169}),
        )
        .await;
    assert_eq!(s, StatusCode::CONFLICT);
    assert_eq!(warning["code"], "owned_game");
    assert_eq!(
        f.call("GET", "/api/v1/wishlist", Value::Null).await.1,
        json!([])
    );
    assert_eq!(
        f.call(
            "POST",
            "/api/v1/wishlist",
            json!({"igdb_id":2,"platform_id":169,"confirm_owned":true})
        )
        .await
        .0,
        StatusCode::CREATED
    );
    assert_eq!(
        f.call("GET", "/api/v1/library", Value::Null)
            .await
            .1
            .as_array()
            .unwrap()
            .len(),
        1
    );
    assert_eq!(
        f.call("POST", &restore, json!({"confirm":true})).await.0,
        StatusCode::NO_CONTENT
    );
    let (_, items) = f.call("GET", "/api/v1/wishlist", Value::Null).await;
    assert_eq!(items.as_array().unwrap().len(), 2);
    assert!(
        items
            .as_array()
            .unwrap()
            .iter()
            .any(|item| item["id"] == id)
    );
    assert_eq!(
        f.call("GET", "/api/v1/library", Value::Null).await.1,
        json!([])
    );
    assert_eq!(
        sqlx::query_scalar::<_, i64>("SELECT COUNT(*) FROM price_observation WHERE link_id=?")
            .bind(link)
            .fetch_one(&pool)
            .await
            .unwrap(),
        1
    );
}

#[tokio::test]
async fn owned_exact_manual_and_catalog_readd_is_confirmed_and_atomic() {
    let f = Fixture::new().await;
    for input in [
        json!({"igdb_id":1,"platform_id":169}),
        json!({"manual_title":"Manual Game","platform_id":169}),
    ] {
        let (_, saved) = f.call("POST", "/api/v1/wishlist", input.clone()).await;
        let id = saved["item"]["id"].as_str().unwrap();
        f.call(
            "POST",
            &format!("/api/v1/wishlist/{id}/purchase"),
            json!({}),
        )
        .await;
        assert_eq!(
            f.call("POST", "/api/v1/wishlist", input.clone()).await.0,
            StatusCode::CONFLICT
        );
        let mut confirmed = input;
        confirmed["confirm_owned"] = json!(true);
        let (status, restored) = f.call("POST", "/api/v1/wishlist", confirmed).await;
        assert_eq!(status, StatusCode::CREATED);
        assert_eq!(restored["item"]["id"], id);
        assert_eq!(
            f.call("GET", "/api/v1/library", Value::Null).await.1,
            json!([])
        );
    }
}

#[tokio::test]
async fn settings_no_longer_carry_the_retired_price_scope_code05() {
    let f = Fixture::new().await;
    let (_, mut settings) = f.call("GET", "/api/v1/settings", Value::Null).await;
    assert!(settings.get("wishlist_price_scope").is_none());
    assert!(
        settings["sources"]
            .as_array()
            .unwrap()
            .iter()
            .all(|s| s["poll_interval_seconds"] == 28800)
    );
    // An older frontend may still send it: ignored, whatever the value.
    settings["wishlist_price_scope"] = json!("invalid");
    let (status, saved) = f.call("PUT", "/api/v1/settings", settings).await;
    assert_eq!(status, StatusCode::OK);
    assert!(saved.get("wishlist_price_scope").is_none());
}

#[tokio::test]
async fn automatic_checks_can_be_paused_and_resumed() {
    let f = Fixture::new().await;
    let (_, status) = f.call("GET", "/api/v1/status/fetch", Value::Null).await;
    assert!(status["paused_at"].is_null());
    let (code, paused) = f
        .call(
            "POST",
            "/api/v1/status/fetch/pause",
            json!({"paused": true}),
        )
        .await;
    assert_eq!(code, StatusCode::OK);
    let since = paused["paused_at"].as_i64().unwrap();
    // Pausing again keeps the start of the pause.
    let (_, again) = f
        .call(
            "POST",
            "/api/v1/status/fetch/pause",
            json!({"paused": true}),
        )
        .await;
    assert_eq!(again["paused_at"].as_i64(), Some(since));
    let (_, status) = f.call("GET", "/api/v1/status/fetch", Value::Null).await;
    assert_eq!(status["paused_at"].as_i64(), Some(since));
    let (_, resumed) = f
        .call(
            "POST",
            "/api/v1/status/fetch/pause",
            json!({"paused": false}),
        )
        .await;
    assert!(resumed["paused_at"].is_null());
    assert_eq!(
        f.call(
            "POST",
            "/api/v1/status/fetch/pause",
            json!({"paused": "yes"})
        )
        .await
        .0,
        StatusCode::BAD_REQUEST
    );
}

#[tokio::test]
async fn a_wish_can_be_paused_on_its_own_and_stays_paused_through_the_global_pause() {
    let f = Fixture::new().await;
    let (_, saved) = f
        .call(
            "POST",
            "/api/v1/wishlist",
            json!({"manual_title":"Pausenspiel","platform_id":169}),
        )
        .await;
    let id = saved["item"]["id"].as_str().unwrap().to_string();
    assert_eq!(saved["item"]["paused"], false);
    let path = format!("/api/v1/wishlist/{id}/pause");
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs() as i64;
    // An end in the past or more than a year ahead is refused.
    for until in [now - 10, now + 400 * 86400] {
        assert_eq!(
            f.call("PUT", &path, json!({"paused":true,"until":until}))
                .await
                .0,
            StatusCode::BAD_REQUEST
        );
    }
    let until = now + 14 * 86400;
    let (code, item) = f
        .call("PUT", &path, json!({"paused":true,"until":until}))
        .await;
    assert_eq!(code, StatusCode::OK);
    assert_eq!(
        (item["paused"].as_bool(), item["paused_until"].as_i64()),
        (Some(true), Some(until))
    );
    // The global pause and its end leave the wish paused.
    f.call(
        "POST",
        "/api/v1/status/fetch/pause",
        json!({"paused": true}),
    )
    .await;
    f.call(
        "POST",
        "/api/v1/status/fetch/pause",
        json!({"paused": false}),
    )
    .await;
    let (_, list) = f.call("GET", "/api/v1/wishlist", Value::Null).await;
    assert_eq!(list[0]["paused"], true);
    // Until resumed by hand, then resumed.
    let (_, item) = f.call("PUT", &path, json!({"paused":true})).await;
    assert_eq!(
        (item["paused"].as_bool(), item["paused_until"].is_null()),
        (Some(true), true)
    );
    let (_, item) = f.call("PUT", &path, json!({"paused":false})).await;
    assert_eq!(item["paused"], false);
    let (_, log) = f
        .call("GET", "/api/v1/log?q=Pausenspiel", Value::Null)
        .await;
    assert_eq!(
        log["entries"][0]["message"],
        "„Pausenspiel“: Abfragen fortgesetzt"
    );
    assert_eq!(
        f.call(
            "PUT",
            "/api/v1/wishlist/unknown/pause",
            json!({"paused":true})
        )
        .await
        .0,
        StatusCode::NOT_FOUND
    );
}

#[tokio::test]
async fn wishlist_columns_can_be_hidden_and_the_opener_chosen() {
    let f = Fixture::new().await;
    let (_, mut settings) = f.call("GET", "/api/v1/settings", Value::Null).await;
    assert_eq!(settings["wishlist_hidden"], json!([]));
    assert_eq!(settings["wishlist_open"], "button");
    settings["wishlist_hidden"] = json!(["trend", "target"]);
    settings["wishlist_open"] = json!("title");
    let (code, saved) = f.call("PUT", "/api/v1/settings", settings.clone()).await;
    assert_eq!(code, StatusCode::OK);
    assert_eq!(saved["wishlist_hidden"], json!(["trend", "target"]));
    assert_eq!(saved["wishlist_open"], "title");
    // Without the details button the button column may be hidden, the game column (title, cover) not.
    settings["wishlist_hidden"] = json!(["open"]);
    assert_eq!(
        f.call("PUT", "/api/v1/settings", settings.clone()).await.0,
        StatusCode::OK
    );
    for (hidden, open) in [
        (json!(["game"]), "title"),
        (json!(["game"]), "cover"),
        (json!(["open"]), "button"),
        (json!(["trend", "trend"]), "button"),
        (json!(["sparkline"]), "button"),
        (json!([]), "row"),
    ] {
        settings["wishlist_hidden"] = hidden;
        settings["wishlist_open"] = json!(open);
        assert_eq!(
            f.call("PUT", "/api/v1/settings", settings.clone()).await.0,
            StatusCode::BAD_REQUEST
        );
    }
    // A client that sends neither keeps both.
    let mut without = settings.clone();
    let object = without.as_object_mut().unwrap();
    object.remove("wishlist_hidden");
    object.remove("wishlist_open");
    let (_, kept) = f.call("PUT", "/api/v1/settings", without).await;
    assert_eq!(kept["wishlist_hidden"], json!(["open"]));
    assert_eq!(kept["wishlist_open"], "title");
}

#[tokio::test]
async fn the_direction_of_the_price_arrows_is_a_setting() {
    let f = Fixture::new().await;
    let (_, mut settings) = f.call("GET", "/api/v1/settings", Value::Null).await;
    assert_eq!(
        settings["trend_arrows"], "price",
        "1.1.3 default: the arrow follows the price"
    );
    settings["trend_arrows"] = json!("rating");
    let (code, saved) = f.call("PUT", "/api/v1/settings", settings.clone()).await;
    assert_eq!(code, StatusCode::OK);
    assert_eq!(saved["trend_arrows"], "rating");
    settings["trend_arrows"] = json!("up");
    assert_eq!(
        f.call("PUT", "/api/v1/settings", settings.clone()).await.0,
        StatusCode::BAD_REQUEST
    );
    // A client that does not send it (an older page) keeps it.
    settings.as_object_mut().unwrap().remove("trend_arrows");
    let (_, kept) = f.call("PUT", "/api/v1/settings", settings).await;
    assert_eq!(kept["trend_arrows"], "rating");
}

#[tokio::test]
async fn the_vpn_surcharge_in_the_saving_column_is_a_setting() {
    let f = Fixture::new().await;
    let (_, mut settings) = f.call("GET", "/api/v1/settings", Value::Null).await;
    assert_eq!(settings["vpn_surcharge"], true, "1.3.1 default: shown");
    settings["vpn_surcharge"] = json!(false);
    let (code, saved) = f.call("PUT", "/api/v1/settings", settings.clone()).await;
    assert_eq!(code, StatusCode::OK);
    assert_eq!(saved["vpn_surcharge"], false);
    settings["vpn_surcharge"] = json!("ja");
    assert_eq!(
        f.call("PUT", "/api/v1/settings", settings.clone()).await.0,
        StatusCode::BAD_REQUEST
    );
    // A client that does not send it (an older page) keeps it.
    settings.as_object_mut().unwrap().remove("vpn_surcharge");
    let (_, kept) = f.call("PUT", "/api/v1/settings", settings).await;
    assert_eq!(kept["vpn_surcharge"], false);
}

#[tokio::test]
async fn the_comparison_of_editions_can_be_switched_off() {
    let f = Fixture::new().await;
    let (_, mut settings) = f.call("GET", "/api/v1/settings", Value::Null).await;
    assert_eq!(settings["editions_enabled"], true, "1.5.2 default: on");
    settings["editions_enabled"] = json!(false);
    let (code, saved) = f.call("PUT", "/api/v1/settings", settings.clone()).await;
    assert_eq!(code, StatusCode::OK);
    assert_eq!(saved["editions_enabled"], false);
    // Off: opening a game prepares nothing and answers with the saved edition alone.
    let (_, wish) = f
        .call(
            "POST",
            "/api/v1/wishlist",
            json!({"igdb_id":1,"platform_id":169}),
        )
        .await;
    let id = wish["item"]["id"].as_str().unwrap();
    let path = format!("/api/v1/wishlist/{id}/editions");
    let (code, off) = f.call("POST", &path, json!({})).await;
    assert_eq!(code, StatusCode::OK);
    assert_eq!(off["items"].as_array().unwrap().len(), 1);
    assert_eq!(off["items"][0]["id"], id);
    assert_eq!(off["preparing"], false);
    // A client that does not send it (an older page) keeps it.
    settings.as_object_mut().unwrap().remove("editions_enabled");
    let (_, kept) = f.call("PUT", "/api/v1/settings", settings.clone()).await;
    assert_eq!(kept["editions_enabled"], false);
    // On again: the same request prepares the other edition; off hides it without deleting it.
    settings["editions_enabled"] = json!(true);
    f.call("PUT", "/api/v1/settings", settings.clone()).await;
    let (_, on) = f.call("POST", &path, json!({})).await;
    assert_eq!(on["items"].as_array().unwrap().len(), 2);
    settings["editions_enabled"] = json!(false);
    f.call("PUT", "/api/v1/settings", settings.clone()).await;
    let (_, hidden) = f.call("GET", &path, Value::Null).await;
    assert_eq!(hidden["items"].as_array().unwrap().len(), 1);
    let (_, badges) = f
        .call("GET", "/api/v1/wishlist/price-badges", Value::Null)
        .await;
    assert_eq!(badges.as_object().unwrap().len(), 1);
    let preview = format!("/api/v1/wishlist/{id}/preview");
    assert_eq!(
        f.call("POST", &preview, json!({"igdb_id":2})).await.0,
        StatusCode::CONFLICT
    );
    settings["editions_enabled"] = json!(true);
    f.call("PUT", "/api/v1/settings", settings).await;
    let (_, back) = f.call("GET", &path, Value::Null).await;
    assert_eq!(back["items"].as_array().unwrap().len(), 2);
}

#[tokio::test]
async fn wishlist_column_order_defaults_saves_and_validates() {
    let f = Fixture::new().await;
    let (_, mut settings) = f.call("GET", "/api/v1/settings", Value::Null).await;
    assert_eq!(
        settings["wishlist_columns"],
        json!([
            "game", "price", "world", "best", "save", "target", "status", "trend", "open"
        ])
    );
    let order = json!([
        "open", "game", "price", "world", "best", "save", "target", "status", "trend"
    ]);
    settings["wishlist_columns"] = order.clone();
    assert_eq!(
        f.call("PUT", "/api/v1/settings", settings.clone()).await.1["wishlist_columns"],
        order
    );
    // A client that does not send the order keeps the stored one.
    let mut without = settings.clone();
    without.as_object_mut().unwrap().remove("wishlist_columns");
    assert_eq!(
        f.call("PUT", "/api/v1/settings", without).await.1["wishlist_columns"],
        order
    );
    for bad in [
        json!(["open", "game"]),
        json!([
            "open", "open", "price", "world", "best", "save", "target", "status", "trend"
        ]),
        json!([
            "open", "game", "price", "world", "best", "save", "target", "status", "cover"
        ]),
    ] {
        settings["wishlist_columns"] = bad;
        assert_eq!(
            f.call("PUT", "/api/v1/settings", settings.clone()).await.0,
            StatusCode::BAD_REQUEST
        );
    }
}

#[tokio::test]
async fn saving_unchanged_interval_preserves_schedule_and_edited_interval_reschedules() {
    let f = Fixture::new().await;
    let (_, item) = f
        .call(
            "POST",
            "/api/v1/wishlist",
            json!({"igdb_id":1,"platform_id":169}),
        )
        .await;
    let pool = sqlx::SqlitePool::connect_with(
        sqlx::sqlite::SqliteConnectOptions::new().filename(f.config.data_dir.join("keyhunter.db")),
    )
    .await
    .unwrap();
    let t = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs() as i64;
    let link:i64=sqlx::query_scalar("INSERT INTO offer_link(wish_id,source,url,observed_at) VALUES(?,'eneba','https://www.eneba.com/test',?) RETURNING id")
        .bind(item["item"]["id"].as_str().unwrap()).bind(t).fetch_one(&pool).await.unwrap();
    sqlx::query("INSERT INTO shop_job(source,link_id,due) VALUES('eneba',?,?)")
        .bind(link)
        .bind(t + 40000)
        .execute(&pool)
        .await
        .unwrap();
    let (_, mut settings) = f.call("GET", "/api/v1/settings", Value::Null).await;
    f.call("PUT", "/api/v1/settings", settings.clone()).await;
    let due: i64 = sqlx::query_scalar("SELECT due FROM shop_job WHERE link_id=?")
        .bind(link)
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(due, t + 40000);
    settings["sources"][0]["poll_interval_seconds"] = json!(36000);
    assert_eq!(
        f.call("PUT", "/api/v1/settings", settings).await.0,
        StatusCode::OK
    );
    let due: i64 = sqlx::query_scalar("SELECT due FROM shop_job WHERE link_id=?")
        .bind(link)
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(due, t + 36000);
}

#[tokio::test]
/// 0.9.0: with 100 wishes a library entry is restored at once; there is no capacity left to wait for.
async fn library_restore_with_100_wishes_works_without_a_limit() {
    let f = Fixture::new().await;
    let (_, saved) = f
        .call(
            "POST",
            "/api/v1/wishlist",
            json!({"igdb_id":1,"platform_id":169}),
        )
        .await;
    let id = saved["item"]["id"].as_str().unwrap();
    assert_eq!(
        request(&f.app, "GET", "/api/v1/library", Value::Null, None, None)
            .await
            .0,
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(
        request(
            &f.app,
            "POST",
            &format!("/api/v1/wishlist/{id}/purchase"),
            json!({}),
            Some(&f.cookie),
            None
        )
        .await
        .0,
        StatusCode::FORBIDDEN
    );
    f.call(
        "POST",
        &format!("/api/v1/wishlist/{id}/purchase"),
        json!({}),
    )
    .await;
    for other in [5, 6] {
        assert_eq!(
            f.call(
                "POST",
                "/api/v1/wishlist",
                json!({"igdb_id":other,"platform_id":169})
            )
            .await
            .0,
            StatusCode::CREATED,
            "Remasters and sequels are not the owned edition family"
        );
    }
    let pool = sqlx::SqlitePool::connect_with(
        sqlx::sqlite::SqliteConnectOptions::new().filename(f.config.data_dir.join("keyhunter.db")),
    )
    .await
    .unwrap();
    for n in 0..98 {
        let key = format!("capacity-{n}");
        sqlx::query("INSERT INTO game(id,manual_title,manual_key,created_at) VALUES(?,?,?,1)")
            .bind(&key)
            .bind(&key)
            .bind(&key)
            .execute(&pool)
            .await
            .unwrap();
        sqlx::query(
            "INSERT INTO wishlist_item(id,game_id,platform_id,created_at) VALUES(?,?,169,1)",
        )
        .bind(&key)
        .bind(&key)
        .execute(&pool)
        .await
        .unwrap();
    }
    let path = format!("/api/v1/library/{id}/restore");
    assert_eq!(
        f.call("GET", "/api/v1/library", Value::Null).await.1[0]["id"],
        id
    );
    assert_eq!(
        f.call("POST", &path, json!({"confirm":true})).await.0,
        StatusCode::NO_CONTENT
    );
    assert_eq!(
        f.call("GET", "/api/v1/wishlist", Value::Null)
            .await
            .1
            .as_array()
            .unwrap()
            .len(),
        101
    );
}

#[tokio::test]
async fn saved_badges_distinguish_unqueried_empty_error_and_retained_observations() {
    let f = Fixture::new().await;
    let (_, saved) = f
        .call(
            "POST",
            "/api/v1/wishlist",
            json!({"igdb_id":1,"platform_id":169}),
        )
        .await;
    let id = saved["item"]["id"].as_str().unwrap();
    let badges = "/api/v1/wishlist/price-badges";
    assert_eq!(
        f.call("GET", badges, Value::Null).await.1[id]["state"],
        "unknown"
    );
    let pool = sqlx::SqlitePool::connect_with(
        sqlx::sqlite::SqliteConnectOptions::new().filename(f.config.data_dir.join("keyhunter.db")),
    )
    .await
    .unwrap();
    let t = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs() as i64;
    sqlx::query("UPDATE shop_job SET checked_at=? WHERE wish_id=?")
        .bind(t)
        .bind(id)
        .execute(&pool)
        .await
        .unwrap();
    assert_eq!(
        f.call("GET", badges, Value::Null).await.1[id]["state"],
        "no_offer"
    );
    sqlx::query("UPDATE shop_job SET last_error='network' WHERE wish_id=?")
        .bind(id)
        .execute(&pool)
        .await
        .unwrap();
    assert_eq!(
        f.call("GET", badges, Value::Null).await.1[id]["state"],
        "error"
    );
    let product = json!({"id":"fixture","name":"Example","title":"Example","platform_ids":[169],"key_game":true,"region":"Global","allowed":["DE"],"blocked":[],"purchase_country":"DE","offers":[{"id":"quote","cents":1250,"seller":null}],"availability":"in_stock"});
    let link:i64=sqlx::query_scalar("INSERT INTO offer_link(wish_id,source,url,latest,observed_at) VALUES(?,'eneba','https://www.eneba.com/de/xbox-example-key-global',?,?) RETURNING id").bind(id).bind(product.to_string()).bind(t-90000).fetch_one(&pool).await.unwrap();
    let (_, mut settings) = f.call("GET", "/api/v1/settings", Value::Null).await;
    settings["target_country"] = json!("DE");
    f.call("PUT", "/api/v1/settings", settings.clone()).await;
    assert_eq!(
        f.call("GET", badges, Value::Null).await.1[id]["state"],
        "review"
    );
    f.call(
        "PUT",
        &format!("/api/v1/wishlist/{id}/offers/{link}"),
        json!({"decision":"confirmed"}),
    )
    .await;
    sqlx::query("UPDATE offer_link SET last_error='network',attempted_at=? WHERE id=?")
        .bind(t)
        .bind(link)
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("UPDATE shop_state SET retry_at=? WHERE source='eneba'")
        .bind(t + 3600)
        .execute(&pool)
        .await
        .unwrap();
    let (_, data) = f.call("GET", badges, Value::Null).await;
    assert_eq!(data[id]["state"], "price");
    assert_eq!(data[id]["cents"], 1250);
    assert_eq!(data[id]["stale"], true);
    assert_eq!(data[id]["observed_at"], t - 90000);
    let (_, items) = f.call("GET", "/api/v1/wishlist", Value::Null).await;
    assert_eq!(
        items[0]["price_badge"]["cents"], 1250,
        "first list response already contains the saved price"
    );
    settings["target_country"] = json!("AT");
    f.call("PUT", "/api/v1/settings", settings.clone()).await;
    assert_eq!(
        f.call("GET", badges, Value::Null).await.1[id]["state"],
        "no_offer"
    );
    // Still nothing valid in AT, and the world comparison only uses current observations, so the day-old price is not
    // repeated there.
    let (_, shown) = f.call("GET", badges, Value::Null).await;
    assert_eq!(shown[id]["state"], "no_offer");
    assert!(shown[id]["cents"].is_null(), "no price is valid in AT");
    assert!(shown[id]["world"].is_null());
    settings["target_country"] = json!("DE");
    f.call("PUT", "/api/v1/settings", settings).await;
    assert_eq!(
        f.call("GET", badges, Value::Null).await.1[id]["cents"],
        1250
    );
    sqlx::query(
        "UPDATE offer_link SET latest=json_set(latest,'$.availability','sold_out') WHERE id=?",
    )
    .bind(link)
    .execute(&pool)
    .await
    .unwrap();
    assert!(
        f.call("GET", badges, Value::Null).await.1[id]["cents"].is_null(),
        "a known withdrawal must not retain a sold-out price"
    );

    sqlx::query("UPDATE shop_state SET retry_at=0 WHERE source='eneba'")
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("UPDATE shop_job SET due=? WHERE wish_id=?")
        .bind(t + 3600)
        .bind(id)
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("UPDATE offer_link SET review='rejected' WHERE id=?")
        .bind(link)
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("INSERT OR REPLACE INTO shop_job(source,link_id,due) VALUES('eneba',?,0)")
        .bind(link)
        .execute(&pool)
        .await
        .unwrap();
    assert_eq!(
        f.call("GET", badges, Value::Null).await.1[id]["pending"],
        false,
        "a rejected product must not permanently trigger fast polling",
    );
}

#[tokio::test]
async fn preparing_all_editions_preserves_the_saved_selection_and_exposes_preview_badges() {
    let f = Fixture::new().await;
    let (_, saved) = f
        .call(
            "POST",
            "/api/v1/wishlist",
            json!({"igdb_id":1,"platform_id":169}),
        )
        .await;
    let id = saved["item"]["id"].as_str().unwrap();
    let path = format!("/api/v1/wishlist/{id}/editions");
    let (status, prepared) = f.call("POST", &path, json!({})).await;
    assert_eq!(status, StatusCode::OK);
    let items = prepared["items"].as_array().unwrap();
    assert_eq!(items.len(), 2);
    let premium = items.iter().find(|i| i["game"]["igdb_id"] == 2).unwrap();
    let preview_id = premium["id"].as_str().unwrap();
    assert_eq!(premium["price_badge"]["state"], "unknown");
    assert_eq!(
        f.call("GET", "/api/v1/wishlist", Value::Null)
            .await
            .1
            .as_array()
            .unwrap()
            .len(),
        1
    );
    assert_eq!(
        f.call("GET", "/api/v1/wishlist/price-badges", Value::Null)
            .await
            .1[preview_id]["state"],
        "unknown"
    );
    let pool = sqlx::SqlitePool::connect_with(
        sqlx::sqlite::SqliteConnectOptions::new().filename(f.config.data_dir.join("keyhunter.db")),
    )
    .await
    .unwrap();
    let t = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs() as i64;
    let product = json!({"id":"premium-fixture","name":"Example Premium","title":"Example Premium","platform_ids":[169],"key_game":true,"region":"Global","allowed":["DE"],"blocked":[],"purchase_country":"DE","offers":[{"id":"premium","cents":2345,"seller":null}],"availability":"in_stock"});
    let link:i64=sqlx::query_scalar("INSERT INTO offer_link(wish_id,source,url,latest,observed_at) VALUES(?,'eneba','https://www.eneba.com/de/xbox-example-premium-key-global',?,?) RETURNING id").bind(preview_id).bind(product.to_string()).bind(t).fetch_one(&pool).await.unwrap();
    let (_, mut settings) = f.call("GET", "/api/v1/settings", Value::Null).await;
    settings["target_country"] = json!("DE");
    f.call("PUT", "/api/v1/settings", settings).await;
    assert_eq!(
        f.call(
            "PUT",
            &format!("/api/v1/wishlist/{preview_id}/offers/{link}"),
            json!({"decision":"confirmed"})
        )
        .await
        .0,
        StatusCode::NO_CONTENT
    );
    assert_eq!(
        f.call("GET", "/api/v1/wishlist/price-badges", Value::Null)
            .await
            .1[preview_id]["cents"],
        2345
    );
    assert_eq!(
        f.call("GET", "/api/v1/wishlist", Value::Null).await.1[0]["price_badge"]["state"],
        "unknown",
        "preview price must not replace the saved base edition price"
    );
    assert_eq!(
        // One search per searching source (Eneba and, since 1.5.0, the Xbox Store).
        sqlx::query_scalar::<_, i64>("SELECT COUNT(*) FROM shop_job WHERE wish_id=?")
            .bind(preview_id)
            .fetch_one(&pool)
            .await
            .unwrap(),
        2
    );
    assert_eq!(
        sqlx::query_scalar::<_, i64>("SELECT COUNT(*) FROM edition_watch WHERE wish_id=?")
            .bind(id)
            .fetch_one(&pool)
            .await
            .unwrap(),
        1
    );
    let scoped = format!("/api/v1/wishlist/price-badges?anchor={id}");
    assert_eq!(
        f.call("GET", &scoped, Value::Null).await.1[preview_id]["cents"],
        2345
    );
    assert!(
        f.call("GET", "/api/v1/wishlist/price-badges?anchor=", Value::Null)
            .await
            .1
            .get(preview_id)
            .is_none()
    );
    let (_, again) = f.call("POST", &path, json!({})).await;
    assert_eq!(again["items"].as_array().unwrap().len(), 2);
    let (status, promoted) = f
        .call(
            "POST",
            "/api/v1/wishlist",
            json!({"igdb_id":2,"platform_id":169}),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED);
    assert_eq!(promoted["item"]["id"], preview_id);
    assert_eq!(
        f.call(
            "DELETE",
            &format!("/api/v1/wishlist/{preview_id}"),
            Value::Null
        )
        .await
        .0,
        StatusCode::NO_CONTENT
    );
    let (_, retained) = f.call("GET", &path, Value::Null).await;
    assert!(
        retained["items"]
            .as_array()
            .unwrap()
            .iter()
            .any(|entry| entry["id"] == preview_id && entry["price_badge"]["cents"] == 2345),
        "removing a saved edition must preserve its observations when another saved game still needs its preview"
    );
    sqlx::query(
        "UPDATE shop_job SET lease_until=9999999999,lease_token='inflight-edition' WHERE wish_id=?",
    )
    .bind(preview_id)
    .execute(&pool)
    .await
    .unwrap();
    f.call(
        "POST",
        &format!("/api/v1/wishlist/{id}/purchase"),
        json!({}),
    )
    .await;
    assert_eq!(
        sqlx::query_scalar::<_, i64>("SELECT lease_until FROM shop_job WHERE wish_id=?")
            .bind(preview_id)
            .fetch_one(&pool)
            .await
            .unwrap(),
        0,
        "buying the anchor revokes in-flight preview work"
    );
    assert_eq!(
        f.call("GET", &path, Value::Null).await.0,
        StatusCode::NOT_FOUND
    );
}

#[tokio::test]
async fn fetch_status_reports_queue_budget_and_requested_refreshes() {
    let fx = Fixture::new().await;
    let (s, _, _) = request(
        &fx.app,
        "GET",
        "/api/v1/status/fetch",
        Value::Null,
        None,
        None,
    )
    .await;
    assert_eq!(s, StatusCode::UNAUTHORIZED);

    let (s, wish) = fx
        .call(
            "POST",
            "/api/v1/wishlist",
            json!({"igdb_id":1,"platform_id":169}),
        )
        .await;
    assert!(s.is_success(), "{wish}");
    let (s, status) = fx.call("GET", "/api/v1/status/fetch", Value::Null).await;
    assert_eq!(s, StatusCode::OK, "{status}");
    let eneba = status["shops"]
        .as_array()
        .unwrap()
        .iter()
        .find(|shop| shop["source"] == "eneba")
        .expect("eneba is listed");
    assert_eq!(eneba["budget"]["used"], 0);
    assert!(eneba["budget"]["limit"].as_i64().unwrap() > 0);
    assert_eq!(
        eneba["backlog"]["searches"], 1,
        "the new wish waits for its first search"
    );
    assert_eq!(status["errors_24h"], 0);
    assert_eq!(status["recent_runs"], json!([]));

    let (s, ready, _) = request(&fx.app, "GET", "/health/ready", Value::Null, None, None).await;
    assert_eq!(s, StatusCode::OK, "{ready}");
}

#[tokio::test]
async fn removing_a_library_entry_deletes_it_instead_of_doing_nothing() {
    let f = Fixture::new().await;
    let (_, saved) = f
        .call(
            "POST",
            "/api/v1/wishlist",
            json!({"igdb_id":1,"platform_id":169}),
        )
        .await;
    let id = saved["item"]["id"].as_str().unwrap().to_string();
    let purchase = format!("/api/v1/wishlist/{id}/purchase");
    assert_eq!(
        f.call("POST", &purchase, json!({})).await.0,
        StatusCode::NO_CONTENT
    );
    assert_eq!(
        f.call("GET", "/api/v1/library", Value::Null).await.1[0]["id"],
        id
    );
    assert_eq!(
        f.call("DELETE", &format!("/api/v1/wishlist/{id}"), Value::Null)
            .await
            .0,
        StatusCode::NO_CONTENT
    );
    assert_eq!(
        f.call("GET", "/api/v1/library", Value::Null).await.1,
        json!([])
    );
    assert_eq!(
        f.call("GET", "/api/v1/wishlist", Value::Null).await.1,
        json!([])
    );
}

#[tokio::test]
async fn a_renamed_confirmed_product_keeps_its_price_and_shows_a_hint() {
    let f = Fixture::new().await;
    let (_, saved) = f
        .call(
            "POST",
            "/api/v1/wishlist",
            json!({"igdb_id":1,"platform_id":169}),
        )
        .await;
    let id = saved["item"]["id"].as_str().unwrap().to_string();
    let (_, mut settings) = f.call("GET", "/api/v1/settings", Value::Null).await;
    settings["target_country"] = json!("DE");
    f.call("PUT", "/api/v1/settings", settings).await;
    let pool = sqlx::sqlite::SqlitePoolOptions::new()
        .max_connections(1)
        .connect_with(
            sqlx::sqlite::SqliteConnectOptions::new()
                .filename(f.config.data_dir.join("keyhunter.db")),
        )
        .await
        .unwrap();
    let t = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs() as i64;
    let product = |name: &str| json!({"id":"fixture","name":name,"title":"Example","platform_ids":[169],"key_game":true,"region":"Global","allowed":["DE"],"blocked":[],"purchase_country":"DE","offers":[{"id":"quote","cents":1250,"seller":null}],"availability":"in_stock"});
    let link: i64 = sqlx::query_scalar("INSERT INTO offer_link(wish_id,source,url,latest,observed_at) VALUES(?,'eneba','https://www.eneba.com/de/xbox-example-key-global',?,?) RETURNING id")
        .bind(&id).bind(product("Example Xbox Key").to_string()).bind(t).fetch_one(&pool).await.unwrap();
    let offers = format!("/api/v1/wishlist/{id}/offers");
    // 0.9.1: the wishlist counts the offers and the mappings waiting for the owner.
    async fn counts(f: &Fixture) -> (Option<i64>, Option<i64>) {
        let (_, list) = f.call("GET", "/api/v1/wishlist", Value::Null).await;
        (
            list[0]["offer_count"].as_i64(),
            list[0]["review_count"].as_i64(),
        )
    }
    assert_eq!(
        counts(&f).await,
        (Some(0), Some(1)),
        "unconfirmed: no offer yet, one to review"
    );
    f.call(
        "PUT",
        &format!("{offers}/{link}"),
        json!({"decision":"confirmed"}),
    )
    .await;
    assert_eq!(counts(&f).await, (Some(1), Some(0)));
    assert_eq!(
        f.call("GET", &offers, Value::Null).await.1["links"][0]["renamed"],
        Value::Null
    );
    sqlx::query("UPDATE offer_link SET latest=? WHERE id=?")
        .bind(product("Example Xbox Key GLOBAL (2025)").to_string())
        .bind(link)
        .execute(&pool)
        .await
        .unwrap();
    let (_, view) = f.call("GET", &offers, Value::Null).await;
    assert_eq!(
        view["links"][0]["renamed"],
        json!({"from":"Example Xbox Key","to":"Example Xbox Key GLOBAL (2025)"})
    );
    assert_eq!(view["links"][0]["eligible"], true, "the price still counts");
    assert_eq!(view["best_base"], 1250);
    assert_eq!(
        counts(&f).await,
        (Some(1), Some(1)),
        "renamed: still an offer, worth a look"
    );
    // Confirming again accepts the new title.
    f.call(
        "PUT",
        &format!("{offers}/{link}"),
        json!({"decision":"confirmed"}),
    )
    .await;
    assert_eq!(
        f.call("GET", &offers, Value::Null).await.1["links"][0]["renamed"],
        Value::Null
    );
}

#[tokio::test]
async fn a_product_that_does_not_match_can_be_confirmed_by_hand() {
    let f = Fixture::new().await;
    let (_, saved) = f
        .call(
            "POST",
            "/api/v1/wishlist",
            json!({"igdb_id":1,"platform_id":169}),
        )
        .await;
    let id = saved["item"]["id"].as_str().unwrap().to_string();
    let (_, mut settings) = f.call("GET", "/api/v1/settings", Value::Null).await;
    settings["target_country"] = json!("DE");
    f.call("PUT", "/api/v1/settings", settings).await;
    let pool = sqlx::sqlite::SqlitePoolOptions::new()
        .max_connections(1)
        .connect_with(
            sqlx::sqlite::SqliteConnectOptions::new()
                .filename(f.config.data_dir.join("keyhunter.db")),
        )
        .await
        .unwrap();
    let t = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs() as i64;
    // Found automatically, but the shop title differs from the catalog title: no automatic match.
    let product = |cents: i64| json!({"id":"fixture","name":"Example Deluxe Bundle Xbox Key","title":"Example Deluxe Bundle","platform_ids":[169],"key_game":true,"region":"Global","allowed":["DE"],"blocked":[],"purchase_country":"DE","offers":[{"id":"quote","cents":cents,"seller":null}],"availability":"in_stock"});
    let link: i64 = sqlx::query_scalar("INSERT INTO offer_link(wish_id,source,url,latest,observed_at,auto_discovered) VALUES(?,'eneba','https://www.eneba.com/de/xbox-example-deluxe-key-global',?,?,1) RETURNING id")
        .bind(&id).bind(product(1250).to_string()).bind(t).fetch_one(&pool).await.unwrap();
    let offers = format!("/api/v1/wishlist/{id}/offers");
    let (_, view) = f.call("GET", &offers, Value::Null).await;
    assert_eq!(view["links"][0]["can_confirm"], false);
    assert_eq!(view["best_base"], Value::Null);
    // A plain confirmation is refused; the explicit one by the owner counts.
    let (status, _) = f
        .call(
            "PUT",
            &format!("{offers}/{link}"),
            json!({"decision":"confirmed"}),
        )
        .await;
    assert_eq!(status, StatusCode::CONFLICT);
    let (status, _) = f
        .call(
            "PUT",
            &format!("{offers}/{link}"),
            json!({"decision":"confirmed","manual":true}),
        )
        .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (_, view) = f.call("GET", &offers, Value::Null).await;
    assert_eq!(view["links"][0]["review"], "confirmed");
    assert_eq!(view["links"][0]["manual_match"], true);
    assert_eq!(view["links"][0]["eligible"], true);
    assert_eq!(view["best_base"], 1250);
    let (_, badges) = f
        .call("GET", "/api/v1/wishlist/price-badges", Value::Null)
        .await;
    assert_eq!(badges[&id]["cents"], 1250);
    // Another product behind the link (new fingerprint) needs a new look, like every confirmation.
    sqlx::query("UPDATE offer_link SET latest=? WHERE id=?")
        .bind(
            product(1100)
                .to_string()
                .replace("\"id\":\"fixture\"", "\"id\":\"other\""),
        )
        .bind(link)
        .execute(&pool)
        .await
        .unwrap();
    let (_, view) = f.call("GET", &offers, Value::Null).await;
    assert_eq!(view["links"][0]["review"], "pending");
    assert_eq!(view["best_base"], Value::Null);
    let (_, badges) = f
        .call("GET", "/api/v1/wishlist/price-badges", Value::Null)
        .await;
    assert_eq!(badges[&id]["state"], "review");
    // Rejecting clears the manual match.
    f.call(
        "PUT",
        &format!("{offers}/{link}"),
        json!({"decision":"rejected"}),
    )
    .await;
    let manual: bool = sqlx::query_scalar("SELECT manual_match FROM offer_link WHERE id=?")
        .bind(link)
        .fetch_one(&pool)
        .await
        .unwrap();
    assert!(!manual);
}

#[tokio::test]
async fn api_errors_carry_a_stable_code_next_to_the_message() {
    let f = Fixture::new().await;
    let (status, body, _) =
        request(&f.app, "GET", "/api/v1/wishlist", Value::Null, None, None).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert_eq!(body["code"], "unauthenticated");
    assert!(body["error"].as_str().is_some_and(|m| !m.is_empty()));
    let (status, body) = f
        .call(
            "GET",
            "/api/v1/wishlist/00000000000000000000000000000000/offers",
            Value::Null,
        )
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(body["code"], "not_found");
}

#[tokio::test]
async fn badges_always_compare_the_target_country_with_the_cheapest_region() {
    let f = Fixture::new().await;
    let (_, saved) = f
        .call(
            "POST",
            "/api/v1/wishlist",
            json!({"igdb_id":1,"platform_id":169}),
        )
        .await;
    let id = saved["item"]["id"].as_str().unwrap().to_string();
    let (_, mut settings) = f.call("GET", "/api/v1/settings", Value::Null).await;
    settings["target_country"] = json!("DE");
    f.call("PUT", "/api/v1/settings", settings).await;
    let pool = sqlx::sqlite::SqlitePoolOptions::new()
        .max_connections(1)
        .connect_with(
            sqlx::sqlite::SqliteConnectOptions::new()
                .filename(f.config.data_dir.join("keyhunter.db")),
        )
        .await
        .unwrap();
    let t = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs() as i64;
    let offers = format!("/api/v1/wishlist/{id}/offers");
    for (product, region, allowed, cents) in [
        ("de", "Global", json!(["DE"]), 2890),
        ("in", "India", json!([]), 1290),
    ] {
        let latest = json!({"id":product,"name":"Example","title":"Example","platform_ids":[169],"key_game":true,"region":region,"allowed":allowed,"blocked":[],"purchase_country":"DE","offers":[{"id":product,"cents":cents,"seller":null}],"availability":"in_stock"});
        let link: i64 = sqlx::query_scalar("INSERT INTO offer_link(wish_id,source,url,latest,observed_at) VALUES(?,'eneba',?,?,?) RETURNING id")
            .bind(&id).bind(format!("https://www.eneba.com/de/xbox-example-{product}-key")).bind(latest.to_string()).bind(t)
            .fetch_one(&pool).await.unwrap();
        f.call(
            "PUT",
            &format!("{offers}/{link}"),
            json!({"decision":"confirmed"}),
        )
        .await;
    }
    let (_, badges) = f
        .call("GET", "/api/v1/wishlist/price-badges", Value::Null)
        .await;
    assert_eq!(
        badges[&id]["cents"], 2890,
        "the badge counts only offers valid in DE"
    );
    assert_eq!(badges[&id]["world"]["cents"], 1290);
    assert_eq!(badges[&id]["world"]["region"], "India");
    assert_eq!(badges[&id]["world"]["source"], "eneba");
    assert_eq!(
        badges[&id]["source"], "eneba",
        "the badge names the shop of its price"
    );
    assert!(badges[&id]["region"].is_string() || badges[&id]["region"].is_null());
    let (_, items) = f.call("GET", "/api/v1/wishlist", Value::Null).await;
    assert_eq!(items[0]["price_badge"]["world"]["cents"], 1290);
}

async fn fetch_budget(f: &Fixture) -> Value {
    let (_, status) = f.call("GET", "/api/v1/status/fetch", Value::Null).await;
    status["shops"]
        .as_array()
        .unwrap()
        .iter()
        .find(|shop| shop["source"] == "eneba")
        .unwrap()["budget"]
        .clone()
}

#[tokio::test]
async fn daily_jobs_setting_overrides_the_default_and_shows_in_the_fetch_status() {
    let f = Fixture::new().await;
    let (_, mut settings) = f.call("GET", "/api/v1/settings", Value::Null).await;
    let eneba = |settings: &Value| {
        settings["sources"]
            .as_array()
            .unwrap()
            .iter()
            .find(|s| s["id"] == "eneba")
            .unwrap()
            .clone()
    };
    let default = eneba(&settings)["daily_jobs_default"].as_i64().unwrap();
    assert_eq!(eneba(&settings)["daily_jobs"], default);
    let igdb = settings["sources"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["id"] == "igdb")
        .unwrap();
    assert!(igdb["daily_jobs"].is_null() && igdb["daily_jobs_default"].is_null());
    let budget = fetch_budget(&f).await;
    assert_eq!(budget["limit"], default);
    assert!(matches!(
        budget["limit_source"].as_str(),
        Some("env" | "default")
    ));
    assert_eq!(budget["by_hour"].as_array().unwrap().len(), 24);
    for key in ["used", "demand_per_day", "pace_seconds"] {
        assert!(budget[key].is_i64(), "{key}");
    }

    let set = |settings: &mut Value, value: Value| {
        for source in settings["sources"].as_array_mut().unwrap() {
            if source["id"] == "eneba" {
                source["daily_jobs"] = value.clone();
            }
        }
    };
    set(&mut settings, json!(800));
    let (code, saved) = f.call("PUT", "/api/v1/settings", settings.clone()).await;
    assert_eq!(code, StatusCode::OK);
    assert_eq!(eneba(&saved)["daily_jobs"], 800);
    let budget = fetch_budget(&f).await;
    assert_eq!(
        (budget["limit"].clone(), budget["limit_source"].clone()),
        (json!(800), json!("setting"))
    );
    for invalid in [json!(19), json!(2001), json!("viel")] {
        let mut changed = settings.clone();
        set(&mut changed, invalid);
        let code = f.call("PUT", "/api/v1/settings", changed).await.0;
        assert!(code.is_client_error(), "{code}");
    }
    let mut catalog = settings.clone();
    for source in catalog["sources"].as_array_mut().unwrap() {
        if source["id"] == "igdb" {
            source["daily_jobs"] = json!(100);
        }
    }
    assert_eq!(
        f.call("PUT", "/api/v1/settings", catalog).await.0,
        StatusCode::BAD_REQUEST
    );
    // Null (or the default) clears the setting; the shop follows the default again.
    for clear in [Value::Null, json!(default)] {
        set(&mut settings, json!(800));
        f.call("PUT", "/api/v1/settings", settings.clone()).await;
        set(&mut settings, clear);
        let (code, saved) = f.call("PUT", "/api/v1/settings", settings.clone()).await;
        assert_eq!(code, StatusCode::OK);
        assert_eq!(eneba(&saved)["daily_jobs"], default);
        assert_ne!(fetch_budget(&f).await["limit_source"], "setting");
    }
}

#[tokio::test]
async fn price_badges_carry_a_daily_target_country_trend() {
    let f = Fixture::new().await;
    let (_, saved) = f
        .call(
            "POST",
            "/api/v1/wishlist",
            json!({"igdb_id":1,"platform_id":169}),
        )
        .await;
    let id = saved["item"]["id"].as_str().unwrap().to_string();
    let (_, mut settings) = f.call("GET", "/api/v1/settings", Value::Null).await;
    settings["target_country"] = json!("DE");
    f.call("PUT", "/api/v1/settings", settings).await;
    let pool = sqlx::sqlite::SqlitePoolOptions::new()
        .max_connections(1)
        .connect_with(
            sqlx::sqlite::SqliteConnectOptions::new()
                .filename(f.config.data_dir.join("keyhunter.db")),
        )
        .await
        .unwrap();
    let t = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs() as i64;
    let today = t - t % 86400;
    let quotes = |cents: i64| json!([{"id":"q","cents":cents,"seller":null}]).to_string();
    let product = json!({"id":"global","name":"Example","title":"Example","platform_ids":[169],"key_game":true,"region":"Global","allowed":["DE"],"blocked":[],"purchase_country":"DE","offers":[{"id":"q","cents":1100,"seller":null}],"availability":"in_stock"});
    let link: i64 = sqlx::query_scalar("INSERT INTO offer_link(wish_id,source,url,latest,observed_at) VALUES(?,'eneba','https://www.eneba.com/de/xbox-example-xbox-live-key-global',?,?) RETURNING id")
        .bind(&id).bind(product.to_string()).bind(t - 60).fetch_one(&pool).await.unwrap();
    f.call(
        "PUT",
        &format!("/api/v1/wishlist/{id}/offers/{link}"),
        json!({"decision":"confirmed"}),
    )
    .await;
    let fingerprint: String = sqlx::query_scalar("SELECT fingerprint FROM offer_link WHERE id=?")
        .bind(link)
        .fetch_one(&pool)
        .await
        .unwrap();
    // Before the window, two observations on day 8, one not activatable in DE, today's price,
    // and an observation in another market that never counts.
    for (at, cents, market, activation) in [
        (today - 20 * 86400, 1500, "DE", "confirmed"),
        (today - 5 * 86400 + 100, 1300, "DE", "confirmed"),
        (today - 5 * 86400 + 200, 1200, "DE", "confirmed"),
        (today - 2 * 86400, 1000, "DE", "unknown"),
        (today - 86400, 500, "US", "confirmed"),
        (t - 60, 1100, "DE", "confirmed"),
    ] {
        sqlx::query("INSERT INTO price_observation(link_id,product_id,observed_at,market,fingerprint,offers,activation,availability) VALUES(?,'global',?,?,?,?,?,'in_stock')")
            .bind(link).bind(at).bind(market).bind(&fingerprint).bind(quotes(cents)).bind(activation).execute(&pool).await.unwrap();
    }
    let mut expected = vec![json!(1500); 8];
    expected.extend([json!(1200), json!(1200), json!(1200)]);
    expected.extend([Value::Null, Value::Null, json!(1100)]);
    let (_, badges) = f
        .call("GET", "/api/v1/wishlist/price-badges", Value::Null)
        .await;
    assert_eq!(badges[&id]["trend"], json!(expected));
    let (_, list) = f.call("GET", "/api/v1/wishlist", Value::Null).await;
    assert_eq!(list[0]["price_badge"]["trend"], json!(expected));
    // 1.1.2: the last change of each price. Before 11,00 € there was no valid DE price (not activatable), so no
    // arrow; the cheapest region in stock went from 5,00 € (US) to 11,00 €.
    assert_eq!(badges[&id]["change"], Value::Null);
    assert_eq!(
        badges[&id]["world"]["change"],
        json!({"previous_cents":500,"changed_at":t - 60})
    );
    // A new fetch (new observation and observation time of the link) updates the cached trend.
    sqlx::query("INSERT INTO price_observation(link_id,product_id,observed_at,market,fingerprint,offers,activation,availability) VALUES(?,'global',?,'DE',?,?,'confirmed','in_stock')")
        .bind(link).bind(t - 30).bind(&fingerprint).bind(quotes(900)).execute(&pool).await.unwrap();
    let mut cheaper = product.clone();
    cheaper["offers"][0]["cents"] = json!(900);
    sqlx::query("UPDATE offer_link SET observed_at=?,latest=? WHERE id=?")
        .bind(t - 30)
        .bind(cheaper.to_string())
        .bind(link)
        .execute(&pool)
        .await
        .unwrap();
    expected[13] = json!(900);
    let (_, badges) = f
        .call("GET", "/api/v1/wishlist/price-badges", Value::Null)
        .await;
    assert_eq!(badges[&id]["trend"], json!(expected));
    assert_eq!(badges[&id]["cents"], 900);
    let cheaper = json!({"previous_cents":1100,"changed_at":t - 30});
    assert_eq!(badges[&id]["change"], cheaper);
    assert_eq!(badges[&id]["world"]["change"], cheaper);
    // A rejected link no longer contributes.
    f.call(
        "PUT",
        &format!("/api/v1/wishlist/{id}/offers/{link}"),
        json!({"decision":"rejected"}),
    )
    .await;
    let (_, badges) = f
        .call("GET", "/api/v1/wishlist/price-badges", Value::Null)
        .await;
    assert_eq!(badges[&id]["trend"], json!(vec![Value::Null; 14]));
}

#[tokio::test]
async fn games_can_be_added_straight_to_the_library() {
    let f = Fixture::new().await;
    // A catalog game and a manual title go straight into the library, without a wish or a shop search.
    let (status, added) = f
        .call(
            "POST",
            "/api/v1/library",
            json!({"igdb_id":1,"platform_id":169}),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED);
    assert_eq!(added["created"], true);
    assert!(added["item"]["acquired_at"].as_i64().unwrap() > 0);
    let id = added["item"]["id"].as_str().unwrap().to_string();
    let (status, manual) = f
        .call(
            "POST",
            "/api/v1/library",
            json!({"manual_title":"Old Disc Game","platform_id":49}),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED);
    assert_eq!(manual["item"]["manual_title"], "Old Disc Game");
    let (_, owned) = f.call("GET", "/api/v1/library", Value::Null).await;
    assert_eq!(owned.as_array().unwrap().len(), 2);
    assert_eq!(
        f.call("GET", "/api/v1/wishlist", Value::Null).await.1,
        json!([])
    );
    let pool = sqlx::SqlitePool::connect_with(
        sqlx::sqlite::SqliteConnectOptions::new().filename(f.config.data_dir.join("keyhunter.db")),
    )
    .await
    .unwrap();
    assert_eq!(
        sqlx::query_scalar::<_, i64>("SELECT COUNT(*) FROM shop_job WHERE wish_id IS NOT NULL")
            .fetch_one(&pool)
            .await
            .unwrap(),
        0,
        "nothing is searched for a game already owned"
    );
    // Adding it again returns the same entry.
    let (status, again) = f
        .call(
            "POST",
            "/api/v1/library",
            json!({"igdb_id":1,"platform_id":169}),
        )
        .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        (again["item"]["id"].as_str(), again["created"].clone()),
        (Some(id.as_str()), json!(false))
    );

    // A game on the wishlist moves over only after confirmation, as if bought; its alert stops.
    let (_, wish) = f
        .call(
            "POST",
            "/api/v1/wishlist",
            json!({"igdb_id":6,"platform_id":169}),
        )
        .await;
    let wish_id = wish["item"]["id"].as_str().unwrap().to_string();
    sqlx::query("INSERT INTO alert_rule(wish_id,mode,basis,enabled) VALUES(?,'low','base',1)")
        .bind(&wish_id)
        .execute(&pool)
        .await
        .unwrap();
    let input = json!({"igdb_id":6,"platform_id":169});
    let (status, warning) = f.call("POST", "/api/v1/library", input.clone()).await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(warning["code"], "wished_game");
    assert_eq!(
        f.call("GET", "/api/v1/wishlist", Value::Null).await.1[0]["id"],
        wish_id
    );
    let mut confirmed = input;
    confirmed["confirm_wished"] = json!(true);
    let (status, moved) = f.call("POST", "/api/v1/library", confirmed).await;
    assert_eq!(status, StatusCode::CREATED);
    assert_eq!(moved["item"]["id"], wish_id);
    assert_eq!(
        f.call("GET", "/api/v1/wishlist", Value::Null).await.1,
        json!([])
    );
    assert!(
        !sqlx::query_scalar::<_, bool>("SELECT enabled FROM alert_rule WHERE wish_id=?")
            .bind(&wish_id)
            .fetch_one(&pool)
            .await
            .unwrap()
    );
    // Same checks as the wishlist: unknown platform, empty title, both or neither field.
    for bad in [
        json!({"igdb_id":1,"platform_id":6}),
        json!({"manual_title":" ","platform_id":169}),
        json!({"igdb_id":1,"manual_title":"Both","platform_id":169}),
        json!({"platform_id":169}),
    ] {
        assert_eq!(
            f.call("POST", "/api/v1/library", bad).await.0,
            StatusCode::BAD_REQUEST
        );
    }
}

/// 1.1.4: a shop product belongs to one game of the list. The check before the add names the game that holds it, the add
/// itself is refused, a Driffle product counts by its id also under a renamed slug, and a set-aside link holds nothing.
#[tokio::test]
async fn a_product_link_is_assigned_to_one_game_only() {
    let f = Fixture::new().await;
    let mut ids = Vec::new();
    for igdb in [1, 2] {
        let (_, saved) = f
            .call(
                "POST",
                "/api/v1/wishlist",
                json!({"igdb_id":igdb,"platform_id":169}),
            )
            .await;
        ids.push(saved["item"]["id"].as_str().unwrap().to_string());
    }
    let (first, second) = (&ids[0], &ids[1]);
    // Driffle is switched off in the fixture.
    let pool = sqlx::sqlite::SqlitePoolOptions::new()
        .max_connections(1)
        .connect_with(
            sqlx::sqlite::SqliteConnectOptions::new()
                .filename(f.config.data_dir.join("keyhunter.db")),
        )
        .await
        .unwrap();
    sqlx::query("UPDATE source_settings SET enabled=1 WHERE id='driffle'")
        .execute(&pool)
        .await
        .unwrap();
    let url = "https://driffle.com/de/some-game-ar-xbox-series-xs-xbox-live-digital-code-p9896327";
    let renamed =
        "https://driffle.com/some-game-deluxe-ar-xbox-series-xs-xbox-live-digital-key-p9896327";
    let check = |wish: &str, url: &str| {
        format!(
            "/api/v1/wishlist/{wish}/offers/assigned?url={}",
            url.replace(':', "%3A").replace('/', "%2F")
        )
    };
    let (status, free) = f.call("GET", &check(second, url), Value::Null).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(free, json!({"valid":true,"here":false,"assigned":[]}));
    let (_, invalid) = f
        .call("GET", &check(second, "https://example.com/x"), Value::Null)
        .await;
    assert_eq!(invalid["valid"], false);

    let offers = |wish: &str| format!("/api/v1/wishlist/{wish}/offers");
    assert_eq!(
        f.call("POST", &offers(first), json!({ "url": url }))
            .await
            .0,
        StatusCode::ACCEPTED
    );
    // The same product again, here or under the renamed slug: refused before and on the add.
    for candidate in [url, renamed] {
        let (_, here) = f.call("GET", &check(first, candidate), Value::Null).await;
        assert_eq!(here["here"], true, "{candidate}");
        assert_eq!(
            f.call("POST", &offers(first), json!({ "url": candidate }))
                .await
                .0,
            StatusCode::CONFLICT,
            "{candidate}"
        );
        let (_, held) = f.call("GET", &check(second, candidate), Value::Null).await;
        assert_eq!(held["here"], false);
        assert_eq!(held["assigned"][0]["wish_id"], first.as_str());
        assert!(held["assigned"][0]["name"].is_string());
        assert_eq!(held["assigned"][0]["platform_id"], 169);
        let (status, refused) = f
            .call("POST", &offers(second), json!({ "url": candidate }))
            .await;
        assert_eq!(status, StatusCode::CONFLICT, "{candidate}");
        assert!(
            refused["error"]
                .as_str()
                .unwrap()
                .contains("Doppelte Zuordnungen")
        );
    }

    // An assignment from before 1.1.4 that holds the product twice: both rows carry the other game.
    sqlx::query("INSERT INTO offer_link(wish_id,source,url) VALUES(?,'driffle',?)")
        .bind(second)
        .bind(renamed.replace("driffle.com/", "driffle.com/de/"))
        .execute(&pool)
        .await
        .unwrap();
    for (wish, other) in [(first, second), (second, first)] {
        let (_, view) = f.call("GET", &offers(wish), Value::Null).await;
        assert_eq!(
            view["links"][0]["assigned_elsewhere"][0]["wish_id"],
            other.as_str()
        );
    }
    // Set aside ("Verwerfen") on the second game, the product is the first one's alone again.
    let link: i64 = sqlx::query_scalar("SELECT id FROM offer_link WHERE wish_id=?")
        .bind(second)
        .fetch_one(&pool)
        .await
        .unwrap();
    f.call(
        "PUT",
        &format!("{}/{link}", offers(second)),
        json!({"decision":"rejected"}),
    )
    .await;
    let (_, view) = f.call("GET", &offers(first), Value::Null).await;
    assert_eq!(view["links"][0]["assigned_elsewhere"], json!([]));
    let (_, view) = f.call("GET", &offers(second), Value::Null).await;
    assert_eq!(view["links"][0]["assigned_elsewhere"], json!([]));
}

/// 0.7.3: a completely wrong mapping is deleted with its prices; the automatic search leaves it
/// out from then on, adding the link by hand brings it back.
#[tokio::test]
async fn wrong_mappings_can_be_deleted_and_added_back_by_hand() {
    let f = Fixture::new().await;
    let (_, saved) = f
        .call(
            "POST",
            "/api/v1/wishlist",
            json!({"igdb_id":1,"platform_id":169}),
        )
        .await;
    let id = saved["item"]["id"].as_str().unwrap();
    let url = "https://www.eneba.com/de/xbox-wrong-game-xbox-live-key-global";
    let offers = format!("/api/v1/wishlist/{id}/offers");
    assert_eq!(
        f.call("POST", &offers, json!({ "url": url })).await.0,
        StatusCode::ACCEPTED
    );
    let pool = sqlx::sqlite::SqlitePoolOptions::new()
        .max_connections(1)
        .connect_with(
            sqlx::sqlite::SqliteConnectOptions::new()
                .filename(f.config.data_dir.join("keyhunter.db")),
        )
        .await
        .unwrap();
    let link: i64 = sqlx::query_scalar("SELECT id FROM offer_link WHERE url=?")
        .bind(url)
        .fetch_one(&pool)
        .await
        .unwrap();
    sqlx::query("INSERT INTO price_observation(link_id,product_id,observed_at,market,fingerprint,offers,activation,availability) VALUES(?,'p',1,'DE','f','[]','unknown','in_stock')")
        .bind(link).execute(&pool).await.unwrap();

    let path = format!("/api/v1/wishlist/{id}/offers/{link}");
    assert_eq!(
        f.call("DELETE", &path, Value::Null).await.0,
        StatusCode::NO_CONTENT
    );
    assert_eq!(
        f.call("DELETE", &path, Value::Null).await.0,
        StatusCode::NOT_FOUND
    );
    for query in [
        "SELECT COUNT(*) FROM offer_link",
        "SELECT COUNT(*) FROM price_observation",
        "SELECT COUNT(*) FROM shop_job WHERE link_id IS NOT NULL",
    ] {
        assert_eq!(
            sqlx::query_scalar::<_, i64>(query)
                .fetch_one(&pool)
                .await
                .unwrap(),
            0,
            "{query}"
        );
    }
    let blocked: Vec<String> =
        sqlx::query_scalar("SELECT url FROM offer_link_block WHERE wish_id=?")
            .bind(id)
            .fetch_all(&pool)
            .await
            .unwrap();
    assert_eq!(blocked, [url]);
    assert!(
        f.call("GET", &offers, Value::Null).await.1["links"]
            .as_array()
            .unwrap()
            .is_empty()
    );

    // Added by hand again, the block is gone.
    assert_eq!(
        f.call("POST", &offers, json!({ "url": url })).await.0,
        StatusCode::ACCEPTED
    );
    assert_eq!(
        sqlx::query_scalar::<_, i64>("SELECT COUNT(*) FROM offer_link_block")
            .fetch_one(&pool)
            .await
            .unwrap(),
        0
    );
    assert_eq!(
        f.call("GET", &offers, Value::Null).await.1["links"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
}

/// 0.7.3: the badge also carries the prices compared by estimated totals (switch "Mit Gebühren"),
/// and the estimated total of the base price shown.
#[tokio::test]
async fn badges_carry_prices_with_the_estimated_shop_fee() {
    let f = Fixture::new().await;
    let (_, saved) = f
        .call(
            "POST",
            "/api/v1/wishlist",
            json!({"igdb_id":1,"platform_id":169}),
        )
        .await;
    let id = saved["item"]["id"].as_str().unwrap();
    let (_, mut settings) = f.call("GET", "/api/v1/settings", Value::Null).await;
    settings["target_country"] = json!("DE");
    f.call("PUT", "/api/v1/settings", settings).await;
    let pool = sqlx::sqlite::SqlitePoolOptions::new()
        .max_connections(1)
        .connect_with(
            sqlx::sqlite::SqliteConnectOptions::new()
                .filename(f.config.data_dir.join("keyhunter.db")),
        )
        .await
        .unwrap();
    let t = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs() as i64;
    for (region, cents) in [("Global", 1000), ("India", 800)] {
        let quotes = json!([{"id":region,"cents":cents,"seller":null}]);
        let product = json!({"id":region,"name":"Example","title":"Example","platform_ids":[169],"key_game":true,"region":region,"allowed":if region=="Global"{vec!["DE"]}else{vec![]},"blocked":[],"purchase_country":"DE","offers":quotes,"availability":"in_stock"});
        let link:i64=sqlx::query_scalar("INSERT INTO offer_link(wish_id,source,url,latest,observed_at) VALUES(?,'eneba',?,?,?) RETURNING id")
            .bind(id).bind(format!("https://www.eneba.com/de/xbox-example-xbox-live-key-{}",region.to_lowercase())).bind(product.to_string()).bind(t).fetch_one(&pool).await.unwrap();
        f.call(
            "PUT",
            &format!("/api/v1/wishlist/{id}/offers/{link}"),
            json!({"decision":"confirmed"}),
        )
        .await;
        let fingerprint: String =
            sqlx::query_scalar("SELECT fingerprint FROM offer_link WHERE id=?")
                .bind(link)
                .fetch_one(&pool)
                .await
                .unwrap();
        let activation = if region == "Global" {
            "confirmed"
        } else {
            "blocked"
        };
        sqlx::query("INSERT INTO price_observation(link_id,product_id,observed_at,market,fingerprint,offers,activation,availability) VALUES(?,?,?,'DE',?,?,?,'in_stock')")
            .bind(link).bind(region).bind(t).bind(&fingerprint).bind(quotes.to_string()).bind(activation).execute(&pool).await.unwrap();
    }
    let badges = "/api/v1/wishlist/price-badges";
    // Without a fee estimate the totals are unknown.
    let badge = &f.call("GET", badges, Value::Null).await.1[id];
    assert_eq!(badge["cents"], 1000);
    assert_eq!(badge["estimate_cents"], Value::Null);
    assert_eq!(badge["world"]["estimate_cents"], Value::Null);
    assert_eq!(badge["with_fees"]["cents"], Value::Null);
    assert_eq!(badge["with_fees"]["world"], Value::Null);

    sqlx::query(
        "UPDATE source_settings SET fee_estimation_enabled=1,fee_basis_points=1000 WHERE id='eneba'",
    )
    .execute(&pool)
    .await
    .unwrap();
    let badge = &f.call("GET", badges, Value::Null).await.1[id];
    assert_eq!(badge["cents"], 1000);
    assert_eq!(badge["estimate_cents"], 1100);
    assert_eq!(badge["world"]["cents"], 800);
    assert_eq!(badge["world"]["base_cents"], 800);
    assert_eq!(badge["world"]["estimate_cents"], 880);
    let fees = &badge["with_fees"];
    assert_eq!(fees["cents"], 1100);
    assert_eq!(fees["base_cents"], 1000);
    assert_eq!(fees["source"], "eneba");
    assert_eq!(fees["region"], "Global");
    assert_eq!(fees["world"]["cents"], 880);
    assert_eq!(fees["world"]["base_cents"], 800);
    assert_eq!(badge["trend"].as_array().unwrap().last().unwrap(), 1000);
    assert_eq!(fees["trend"].as_array().unwrap().last().unwrap(), 1100);
}

/// 0.8.0: the shopping cart holds each wish once, carries its live price badge, and loses a wish
/// that is bought or deleted.
#[tokio::test]
async fn the_cart_holds_each_wish_once_and_drops_bought_and_deleted_ones() {
    let f = Fixture::new().await;
    let mut ids = vec![];
    for igdb in [1, 6] {
        let (status, saved) = f
            .call(
                "POST",
                "/api/v1/wishlist",
                json!({"igdb_id":igdb,"platform_id":169,"confirm_owned":true}),
            )
            .await;
        assert!(status.is_success(), "{saved}");
        ids.push(saved["item"]["id"].as_str().unwrap().to_string());
    }
    let (a, b) = (&ids[0], &ids[1]);
    assert_eq!(
        f.call("GET", "/api/v1/cart", Value::Null).await.1,
        json!([])
    );
    for id in [b, a] {
        assert_eq!(
            f.call("POST", "/api/v1/cart", json!({ "wish_id": id }))
                .await
                .0,
            StatusCode::CREATED
        );
    }
    // Not twice, and only wishes.
    let (status, body) = f
        .call("POST", "/api/v1/cart", json!({ "wish_id": a }))
        .await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(body["error"], "Dieses Spiel liegt schon im Warenkorb.");
    assert_eq!(
        f.call("POST", "/api/v1/cart", json!({ "wish_id": "missing" }))
            .await
            .0,
        StatusCode::NOT_FOUND
    );
    let (_, cart) = f.call("GET", "/api/v1/cart", Value::Null).await;
    let order: Vec<&str> = cart
        .as_array()
        .unwrap()
        .iter()
        .map(|entry| entry["id"].as_str().unwrap())
        .collect();
    assert_eq!(order, [b.as_str(), a.as_str()], "oldest first");
    assert!(cart[0]["added_at"].is_i64());
    assert_eq!(cart[0]["in_cart"], true);
    assert!(cart[0]["price_badge"].is_object());
    let (_, list) = f.call("GET", "/api/v1/wishlist", Value::Null).await;
    assert!(
        list.as_array()
            .unwrap()
            .iter()
            .all(|item| item["in_cart"] == true)
    );

    // Bought: out of the cart, and it cannot come back while it is in the library.
    assert!(
        f.call("POST", &format!("/api/v1/wishlist/{a}/purchase"), json!({}))
            .await
            .0
            .is_success()
    );
    let (_, cart) = f.call("GET", "/api/v1/cart", Value::Null).await;
    assert_eq!(cart.as_array().unwrap().len(), 1);
    assert_eq!(cart[0]["id"], b.as_str());
    assert_eq!(
        f.call("POST", "/api/v1/cart", json!({ "wish_id": a }))
            .await
            .0,
        StatusCode::NOT_FOUND
    );
    let (_, library) = f.call("GET", "/api/v1/library", Value::Null).await;
    assert_eq!(library[0]["in_cart"], false);

    // Taken out by hand, then put back and the wish deleted.
    let path = format!("/api/v1/cart/{b}");
    assert_eq!(
        f.call("DELETE", &path, Value::Null).await.0,
        StatusCode::NO_CONTENT
    );
    assert_eq!(
        f.call("DELETE", &path, Value::Null).await.0,
        StatusCode::NOT_FOUND
    );
    f.call("POST", "/api/v1/cart", json!({ "wish_id": b }))
        .await;
    f.call("DELETE", &format!("/api/v1/wishlist/{b}"), Value::Null)
        .await;
    assert_eq!(
        f.call("GET", "/api/v1/cart", Value::Null).await.1,
        json!([])
    );
}

/// 1.6.0: "Günstigste Kombination" changes several entries in one step, all or none.
#[tokio::test]
async fn the_cart_takes_a_combination_as_a_whole() {
    let f = Fixture::new().await;
    let mut ids = vec![];
    for igdb in [1, 6] {
        let (_, saved) = f
            .call(
                "POST",
                "/api/v1/wishlist",
                json!({"igdb_id":igdb,"platform_id":169}),
            )
            .await;
        let id = saved["item"]["id"].as_str().unwrap().to_string();
        f.call("POST", "/api/v1/cart", json!({ "wish_id": id }))
            .await;
        ids.push(id);
    }
    let seen = json!([{"wish_id":ids[0],"source":null,"scope":"world"},{"wish_id":ids[1],"source":null,"scope":"world"}]);
    let choices = |second: &str, shop: &str| json!({"expected":seen,"choices":[{"wish_id":ids[0],"source":"eneba","scope":"home"},{"wish_id":second,"source":shop,"scope":"world"}]});
    let mut outdated = choices(&ids[1], "driffle");
    outdated["expected"][1]["source"] = json!("eneba");
    let mut without = choices(&ids[1], "driffle");
    without["expected"].as_array_mut().unwrap().pop();
    let chosen = async || -> Vec<(Value, Value)> {
        let (_, cart) = f.call("GET", "/api/v1/cart", Value::Null).await;
        cart.as_array()
            .unwrap()
            .iter()
            .map(|entry| (entry["source"].clone(), entry["scope"].clone()))
            .collect()
    };
    let before = chosen().await;
    for (body, status) in [
        (choices("missing", "driffle"), StatusCode::CONFLICT),
        (choices(&ids[1], "unknown"), StatusCode::BAD_REQUEST),
        (choices(&ids[1], "igdb"), StatusCode::BAD_REQUEST),
        (choices(&ids[0], "driffle"), StatusCode::BAD_REQUEST),
        (
            json!({"expected":seen,"choices":[]}),
            StatusCode::BAD_REQUEST,
        ),
        (outdated, StatusCode::CONFLICT),
        (without, StatusCode::CONFLICT),
    ] {
        assert_eq!(f.call("PUT", "/api/v1/cart", body).await.0, status);
        assert_eq!(chosen().await, before, "nothing is changed halfway");
    }
    let (status, _) = f
        .call("PUT", "/api/v1/cart", choices(&ids[1], "driffle"))
        .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    assert_eq!(
        chosen().await,
        [
            (json!("eneba"), json!("home")),
            (json!("driffle"), json!("world"))
        ]
    );
}

/// 1.6.0: the fixed fee per order: saved and cleared on purpose, kept by a page that does not know it, never for the
/// Xbox Store or IGDB.
#[tokio::test]
async fn the_order_fee_is_saved_per_shop() {
    let f = Fixture::new().await;
    let (_, settings) = f.call("GET", "/api/v1/settings", Value::Null).await;
    let with = |id: &str, fee: Option<Value>| {
        let mut body = settings.clone();
        for source in body["sources"].as_array_mut().unwrap() {
            let source = source.as_object_mut().unwrap();
            if source["id"] == id {
                match &fee {
                    Some(fee) => source.insert("order_fee_cents".into(), fee.clone()),
                    None => source.remove("order_fee_cents"),
                };
            }
        }
        body
    };
    let fee = |body: &Value, id: &str| {
        body["sources"]
            .as_array()
            .unwrap()
            .iter()
            .find(|source| source["id"] == id)
            .unwrap()["order_fee_cents"]
            .clone()
    };
    assert_eq!(fee(&settings, "eneba"), Value::Null);
    for (id, sent, saved) in [
        ("eneba", Some(json!(99)), json!(99)),
        ("eneba", None, json!(99)),
        ("eneba", Some(json!(0)), json!(0)),
        ("eneba", Some(Value::Null), Value::Null),
        ("xbox", Some(json!(99)), Value::Null),
    ] {
        let (status, body) = f.call("PUT", "/api/v1/settings", with(id, sent)).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        assert_eq!(fee(&body, id), saved);
    }
    for (id, sent) in [("eneba", -1), ("eneba", 10_001), ("igdb", 1)] {
        let (status, _) = f
            .call("PUT", "/api/v1/settings", with(id, Some(json!(sent))))
            .await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
    }
}

/// 1.6.0: the facts of the tab "Info" come with the detail read, survive a search and an outage, and stay out of lists.
#[tokio::test]
async fn game_facts_are_read_once_and_outlive_searches_and_outages() {
    let f = Fixture::new().await;
    let pool = sqlx::SqlitePool::connect(&format!(
        "sqlite://{}/keyhunter.db",
        f.config.data_dir.display()
    ))
    .await
    .unwrap();
    let detail = "/api/v1/catalog/games/1?platform=169";
    // A payload saved by a version before 1.6.0 has no facts: the tab reads them although the game itself is fresh.
    f.call(
        "GET",
        "/api/v1/catalog/search?q=example&platform=169",
        Value::Null,
    )
    .await;
    let facts = |body: &Value| body["info"]["genres"].clone();
    f.provider.offline.store(true, Ordering::SeqCst);
    assert_eq!(
        f.call("GET", detail, Value::Null).await.0,
        StatusCode::SERVICE_UNAVAILABLE
    );
    f.provider.offline.store(false, Ordering::SeqCst);
    let (status, body) = f.call("GET", detail, Value::Null).await;
    assert_eq!(
        (status, facts(&body)),
        (StatusCode::OK, json!(["Adventure"]))
    );
    // A search answers without facts and leaves the saved ones.
    let (_, found) = f
        .call(
            "GET",
            "/api/v1/catalog/search?q=example%20two&platform=169",
            Value::Null,
        )
        .await;
    assert!(found["games"][0]["info"].is_null());
    f.provider.offline.store(true, Ordering::SeqCst);
    assert_eq!(
        facts(&f.call("GET", detail, Value::Null).await.1),
        json!(["Adventure"])
    );
    // Facts older than a day still serve while IGDB cannot be reached.
    sqlx::query(
        "UPDATE catalog_game SET fetched_at=0,payload=json_set(payload,'$.info.fetched_at',0) WHERE igdb_id=1",
    )
    .execute(&pool)
    .await
    .unwrap();
    assert_eq!(
        facts(&f.call("GET", detail, Value::Null).await.1),
        json!(["Adventure"])
    );
    f.provider.offline.store(false, Ordering::SeqCst);
    // A search answered from the cache has no facts either.
    let (_, cached) = f
        .call(
            "GET",
            "/api/v1/catalog/search?q=example&platform=169",
            Value::Null,
        )
        .await;
    assert_eq!(cached["cached"], true);
    assert!(cached["games"][0]["info"].is_null());
    let (_, by_id) = f
        .call(
            "GET",
            "/api/v1/catalog/search?q=%231&platform=169",
            Value::Null,
        )
        .await;
    assert_eq!(by_id["games"][0]["igdb_id"], 1);
    assert!(by_id["games"][0]["info"].is_null());
    f.call(
        "POST",
        "/api/v1/wishlist",
        json!({"igdb_id":1,"platform_id":169}),
    )
    .await;
    let (_, list) = f.call("GET", "/api/v1/wishlist", Value::Null).await;
    assert_eq!(list[0]["game"]["igdb_id"], 1);
    assert!(list[0]["game"].get("info").is_none());
}

/// 0.8.1: "Alle" searches every supported Xbox system; Xbox 360 titles can be added by hand.
#[tokio::test]
async fn the_catalog_search_covers_all_xbox_systems_and_older_ones_can_be_added() {
    let f = Fixture::new().await;
    let (status, all) = f
        .call(
            "GET",
            "/api/v1/catalog/search?q=example&platform=0",
            Value::Null,
        )
        .await;
    assert_eq!(status, StatusCode::OK);
    let ids: Vec<i64> = all["games"]
        .as_array()
        .unwrap()
        .iter()
        .map(|game| game["igdb_id"].as_i64().unwrap())
        .collect();
    assert_eq!(ids, [1, 2, 4, 5, 6], "the PC-only game stays out");
    let (_, older) = f
        .call(
            "GET",
            "/api/v1/catalog/search?q=example&platform=12",
            Value::Null,
        )
        .await;
    assert_eq!(older["games"], json!([]));
    assert_eq!(
        f.call(
            "GET",
            "/api/v1/catalog/search?q=example&platform=6",
            Value::Null
        )
        .await
        .0,
        StatusCode::BAD_REQUEST
    );
    for (path, platform) in [("/api/v1/library", 12), ("/api/v1/wishlist", 11)] {
        let (status, saved) = f
            .call(
                "POST",
                path,
                json!({"manual_title":format!("Altes Spiel {platform}"),"platform_id":platform}),
            )
            .await;
        assert!(status.is_success(), "{path}: {saved}");
        assert_eq!(saved["item"]["platform_id"], platform);
    }
}

/// 0.8.1: each cart entry carries every shop's best offers (target country and any region) and
/// keeps its own shop and scope.
#[tokio::test]
async fn cart_entries_carry_offers_per_shop_and_keep_their_own_shop_and_scope() {
    let f = Fixture::new().await;
    let (_, saved) = f
        .call(
            "POST",
            "/api/v1/wishlist",
            json!({"igdb_id":1,"platform_id":169}),
        )
        .await;
    let id = saved["item"]["id"].as_str().unwrap();
    let (_, mut settings) = f.call("GET", "/api/v1/settings", Value::Null).await;
    settings["target_country"] = json!("DE");
    f.call("PUT", "/api/v1/settings", settings).await;
    let pool = sqlx::sqlite::SqlitePoolOptions::new()
        .max_connections(1)
        .connect_with(
            sqlx::sqlite::SqliteConnectOptions::new()
                .filename(f.config.data_dir.join("keyhunter.db")),
        )
        .await
        .unwrap();
    sqlx::query("UPDATE source_settings SET fee_estimation_enabled=1,fee_basis_points=1000 WHERE id='eneba'")
        .execute(&pool)
        .await
        .unwrap();
    let t = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs() as i64;
    for (region, cents) in [("Global", 1000), ("India", 800)] {
        let quotes = json!([{"id":region,"cents":cents,"seller":null}]);
        let product = json!({"id":region,"name":"Example","title":"Example","platform_ids":[169],"key_game":true,"region":region,"allowed":if region=="Global"{vec!["DE"]}else{vec![]},"blocked":[],"purchase_country":"DE","offers":quotes,"availability":"in_stock"});
        let link:i64=sqlx::query_scalar("INSERT INTO offer_link(wish_id,source,url,latest,observed_at) VALUES(?,'eneba',?,?,?) RETURNING id")
            .bind(id).bind(format!("https://www.eneba.com/de/xbox-example-xbox-live-key-{}",region.to_lowercase())).bind(product.to_string()).bind(t).fetch_one(&pool).await.unwrap();
        f.call(
            "PUT",
            &format!("/api/v1/wishlist/{id}/offers/{link}"),
            json!({"decision":"confirmed"}),
        )
        .await;
    }
    // From the Angebote tab: a shop and the target-country scope.
    assert_eq!(
        f.call(
            "POST",
            "/api/v1/cart",
            json!({"wish_id":id,"source":"eneba","scope":"home"})
        )
        .await
        .0,
        StatusCode::CREATED
    );
    let (_, cart) = f.call("GET", "/api/v1/cart", Value::Null).await;
    let entry = &cart[0];
    assert_eq!(
        (&entry["source"], &entry["scope"]),
        (&json!("eneba"), &json!("home"))
    );
    let eneba = &entry["offers"]["eneba"];
    assert_eq!(eneba["home"]["cents"], 1000);
    assert_eq!(eneba["home"]["estimate_cents"], 1100);
    assert_eq!(eneba["home"]["region"], "Global");
    assert_eq!(eneba["world"]["cents"], 800);
    assert_eq!(eneba["world"]["estimate_cents"], 880);
    assert_eq!(eneba["world"]["region"], "India");

    // The cart page switches back to the cheapest shop of any region.
    let path = format!("/api/v1/cart/{id}");
    assert_eq!(
        f.call("PUT", &path, json!({"source":null,"scope":"world"}))
            .await
            .0,
        StatusCode::NO_CONTENT
    );
    let (_, cart) = f.call("GET", "/api/v1/cart", Value::Null).await;
    assert_eq!(
        (&cart[0]["source"], &cart[0]["scope"]),
        (&Value::Null, &json!("world"))
    );
    for body in [
        json!({"source":"gamivo","scope":"world"}),
        json!({"source":null,"scope":"moon"}),
    ] {
        assert_eq!(f.call("PUT", &path, body).await.0, StatusCode::BAD_REQUEST);
    }
    assert_eq!(
        f.call(
            "PUT",
            "/api/v1/cart/missing",
            json!({"source":null,"scope":"world"})
        )
        .await
        .0,
        StatusCode::NOT_FOUND
    );
    // A plain add (the button on the game page) starts with the cheapest shop of any region.
    f.call("DELETE", &path, Value::Null).await;
    f.call("POST", "/api/v1/cart", json!({ "wish_id": id }))
        .await;
    let (_, cart) = f.call("GET", "/api/v1/cart", Value::Null).await;
    assert_eq!(
        (&cart[0]["source"], &cart[0]["scope"]),
        (&Value::Null, &json!("world"))
    );
}

/// 0.8.2: order and hidden columns of the offers table are saved like the wishlist columns; the price stays.
#[tokio::test]
async fn offers_columns_are_saved_and_the_price_cannot_be_hidden() {
    let f = Fixture::new().await;
    let (_, mut settings) = f.call("GET", "/api/v1/settings", Value::Null).await;
    assert_eq!(
        settings["offers_columns"],
        json!([
            "shop", "region", "validity", "price", "diff", "score", "seen"
        ])
    );
    // 0.9.3 (SCORE-03): the Prüftempo column ("score") is hidden by default.
    assert_eq!(settings["offers_hidden"], json!(["score"]));
    settings["offers_columns"] = json!([
        "price", "score", "shop", "region", "validity", "diff", "seen"
    ]);
    settings["offers_hidden"] = json!(["seen", "validity"]);
    let (status, saved) = f.call("PUT", "/api/v1/settings", settings.clone()).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(saved["offers_columns"][1], "score");
    assert_eq!(saved["offers_hidden"], json!(["seen", "validity"]));
    for (key, value) in [
        ("offers_hidden", json!(["price"])),
        ("offers_hidden", json!(["seen", "seen"])),
        ("offers_columns", json!(["price", "shop"])),
        (
            "offers_columns",
            json!([
                "price", "score", "shop", "region", "validity", "diff", "link"
            ]),
        ),
    ] {
        let mut bad = settings.clone();
        bad[key] = value;
        assert_eq!(
            f.call("PUT", "/api/v1/settings", bad).await.0,
            StatusCode::BAD_REQUEST,
            "{key}"
        );
    }
    // Absent keeps what is stored.
    let mut without = settings.clone();
    without.as_object_mut().unwrap().remove("offers_columns");
    without.as_object_mut().unwrap().remove("offers_hidden");
    let (_, kept) = f.call("PUT", "/api/v1/settings", without).await;
    assert_eq!(kept["offers_hidden"], json!(["seen", "validity"]));
}

#[tokio::test]
async fn fetch_runs_carry_their_game_and_can_be_filtered_searched_and_paged() {
    let f = Fixture::new().await;
    let (_, wish) = f
        .call(
            "POST",
            "/api/v1/wishlist",
            json!({"igdb_id":1,"platform_id":169}),
        )
        .await;
    let id = wish["item"]["id"].as_str().unwrap();
    let (s, _) = f.call("POST", "/api/v1/cart", json!({"wish_id": id})).await;
    assert_eq!(s, StatusCode::CREATED);
    let (_, log) = f
        .call("GET", "/api/v1/log?level=info&q=Example", Value::Null)
        .await;
    let entries: Vec<(&str, &str)> = log["entries"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| (e["area"].as_str().unwrap(), e["message"].as_str().unwrap()))
        .collect();
    assert_eq!(
        entries,
        [
            ("Warenkorb", "„Example“ in den Warenkorb gelegt"),
            ("Wunschliste", "„Example“ hinzugefügt"),
        ]
    );
    // The queue preview starts with the first search of the new wish.
    let (_, status) = f.call("GET", "/api/v1/status/fetch", Value::Null).await;
    assert_eq!(status["upcoming_paused"], false);
    let first = &status["upcoming"][0];
    assert_eq!(first["kind"], "search", "{status}");
    assert_eq!(first["wish_id"], id);
    assert_eq!(first["game"], "Example");
    assert_eq!(first["search_page"], 1);
    assert_eq!(first["requested"], false);
    assert!(first["due_at"].is_i64());

    let pool = sqlx::SqlitePool::connect_with(
        sqlx::sqlite::SqliteConnectOptions::new().filename(f.config.data_dir.join("keyhunter.db")),
    )
    .await
    .unwrap();
    let link: i64 = sqlx::query_scalar("INSERT INTO offer_link(wish_id,source,url,latest) VALUES(?,'eneba','https://www.eneba.com/de/xbox-example-key-global','{\"region\":\"Global\"}') RETURNING id")
        .bind(id)
        .fetch_one(&pool)
        .await
        .unwrap();
    let t = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs() as i64;
    let run = |source: &'static str,
               kind: &'static str,
               wish: Option<&str>,
               link: Option<i64>,
               at: i64,
               outcome: &'static str,
               detail: Option<String>| {
        sqlx::query("INSERT INTO job_run(source,kind,wish_id,link_id,started_at,duration_ms,outcome,detail) VALUES(?,?,?,?,?,7,?,?)")
            .bind(source)
            .bind(kind)
            .bind(wish.map(str::to_string))
            .bind(link)
            .bind(at)
            .bind(outcome)
            .bind(detail)
            .execute(&pool)
    };
    run(
        "eneba",
        "product",
        None,
        Some(link),
        t - 1,
        "ok",
        Some("2890 ct".into()),
    )
    .await
    .unwrap();
    sqlx::query("UPDATE job_run SET previous='3190 ct' WHERE detail='2890 ct'")
        .execute(&pool)
        .await
        .unwrap();
    run("eneba", "search", Some(id), None, t - 2, "not_found", None)
        .await
        .unwrap();
    run(
        "driffle",
        "discovery",
        None,
        None,
        t - 3,
        "access_denied",
        None,
    )
    .await
    .unwrap();
    for n in 0..12 {
        run(
            "eneba",
            "discovery",
            None,
            None,
            t - 100 - n,
            "ok",
            Some(format!("{n} Kandidaten")),
        )
        .await
        .unwrap();
    }
    // 1.2.1: the history covers 7 days; an older run that the next fetch has not pruned yet stays hidden.
    run(
        "eneba",
        "discovery",
        None,
        None,
        t - 8 * 86_400,
        "ok",
        Some("Veraltet".into()),
    )
    .await
    .unwrap();
    let runs = |query: &'static str| f.call("GET", query, Value::Null);
    let (s, all) = runs("/api/v1/status/fetch/runs").await;
    assert_eq!(s, StatusCode::OK, "{all}");
    assert_eq!(all["total"], 15);
    assert_eq!(all["page"], 1);
    assert_eq!(all["per_page"], 25);
    let newest = &all["runs"][0];
    assert_eq!(newest["game"], "Example");
    assert_eq!(newest["region"], "Global");
    assert_eq!(newest["link_id"], link);
    assert!(newest["wish_id"].is_null());
    assert_eq!(newest["detail"], "2890 ct");
    assert_eq!(newest["previous"], "3190 ct");
    assert!(all["runs"][1]["previous"].is_null());
    assert_eq!(newest["duration_ms"], 7);
    assert!(newest["id"].is_i64());
    let (_, errors) = runs("/api/v1/status/fetch/runs?tone=error").await;
    assert_eq!(errors["total"], 1);
    assert_eq!(errors["runs"][0]["source"], "driffle");
    assert!(errors["runs"][0]["game"].is_null());
    // 1.1.7: only the runs whose found value changed.
    let (_, changed) = runs("/api/v1/status/fetch/runs?tone=changed").await;
    assert_eq!(changed["total"], 1);
    assert_eq!(changed["runs"][0]["previous"], "3190 ct");
    let (_, warnings) = runs("/api/v1/status/fetch/runs?tone=warn").await;
    assert_eq!(warnings["total"], 1);
    assert_eq!(warnings["runs"][0]["game"], "Example");
    // The search covers the game (any case), detail, shop, outcome and kind.
    for (query, total) in [
        ("/api/v1/status/fetch/runs?q=EXAMPLE", 2),
        ("/api/v1/status/fetch/runs?q=example&tone=ok", 1),
        ("/api/v1/status/fetch/runs?q=kandidaten", 12),
        ("/api/v1/status/fetch/runs?q=driffle", 1),
        ("/api/v1/status/fetch/runs?q=access_denied", 1),
        ("/api/v1/status/fetch/runs?q=search", 1),
        ("/api/v1/status/fetch/runs?q=%25", 0),
        ("/api/v1/status/fetch/runs?q=_", 2),
        ("/api/v1/status/fetch/runs?q=veraltet", 0),
    ] {
        let (_, found) = runs(query).await;
        assert_eq!(found["total"], total, "{query} {found}");
    }
    let (_, page) = runs("/api/v1/status/fetch/runs?page=2&per_page=10").await;
    assert_eq!(page["runs"].as_array().unwrap().len(), 5);
    assert_eq!(page["total"], 15);
    assert_eq!(page["page"], 2);
    let (s, _) = runs("/api/v1/status/fetch/runs?tone=bad").await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    let (_, status) = f.call("GET", "/api/v1/status/fetch", Value::Null).await;
    assert_eq!(status["recent_runs"][0]["game"], "Example");
    assert_eq!(status["recent_runs"][0]["outcome"], "ok");
    assert_eq!(status["recent_runs"].as_array().unwrap().len(), 15);
    let (s, _, _) = request(
        &f.app,
        "GET",
        "/api/v1/status/fetch/runs",
        Value::Null,
        None,
        None,
    )
    .await;
    assert_eq!(s, StatusCode::UNAUTHORIZED);
}

/// CODE-01/PERF-02: the badge, the offer rows and the search state use the scheduler's own rule. A paused wish
/// with due jobs is neither pending nor queued; only a fetch the owner triggered makes the pages poll quickly.
#[tokio::test]
async fn a_paused_wish_is_not_pending_and_only_owner_fetches_are_refreshing() {
    let f = Fixture::new().await;
    let (_, saved) = f
        .call(
            "POST",
            "/api/v1/wishlist",
            json!({"igdb_id":1,"platform_id":169}),
        )
        .await;
    let id = saved["item"]["id"].as_str().unwrap();
    let pool = sqlx::sqlite::SqlitePoolOptions::new()
        .max_connections(1)
        .connect_with(
            sqlx::sqlite::SqliteConnectOptions::new()
                .filename(f.config.data_dir.join("keyhunter.db")),
        )
        .await
        .unwrap();
    let t = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs() as i64;
    let link: i64 = sqlx::query_scalar("INSERT INTO offer_link(wish_id,source,url,review) VALUES(?,'eneba','https://www.eneba.com/de/xbox-example-key-global','confirmed') RETURNING id")
        .bind(id).fetch_one(&pool).await.unwrap();
    sqlx::query("INSERT INTO shop_job(source,link_id,due) VALUES('eneba',?,?)")
        .bind(link)
        .bind(t - 60)
        .execute(&pool)
        .await
        .unwrap();
    let badges = "/api/v1/wishlist/price-badges";
    let offers = format!("/api/v1/wishlist/{id}/offers");
    let state = |badge: &Value| (badge["pending"].clone(), badge["refreshing"].clone());
    // The first search of a new wish is a direct user action.
    let (_, data) = f.call("GET", badges, Value::Null).await;
    assert_eq!(state(&data[id]), (json!(true), json!(true)));
    // Searched before: the due price waits for its turn, without fast polling.
    sqlx::query("UPDATE shop_job SET checked_at=?,initial=0 WHERE wish_id=?")
        .bind(t - 3600)
        .bind(id)
        .execute(&pool)
        .await
        .unwrap();
    let (_, data) = f.call("GET", badges, Value::Null).await;
    assert_eq!(state(&data[id]), (json!(true), json!(false)));
    // Paused on its own with due jobs: nothing waits, nothing searches.
    sqlx::query("UPDATE shop_job SET due=? WHERE wish_id=?")
        .bind(t - 60)
        .bind(id)
        .execute(&pool)
        .await
        .unwrap();
    let (code, _) = f
        .call(
            "PUT",
            &format!("/api/v1/wishlist/{id}/pause"),
            json!({"paused":true}),
        )
        .await;
    assert_eq!(code, StatusCode::OK);
    let (_, data) = f.call("GET", badges, Value::Null).await;
    assert_eq!(state(&data[id]), (json!(false), json!(false)));
    let (_, view) = f.call("GET", &offers, Value::Null).await;
    assert_eq!(view["links"][0]["queued"], false);
    assert_eq!(view["links"][0]["can_confirm"], false, "nothing read yet");
    assert_eq!(view["searches"][0]["status"], "paused");
    assert_eq!(
        view["discovery_running"], false,
        "a discovery does not search for a paused wish"
    );
    assert_eq!(view["price_badge"]["pending"], false);
    let (_, status) = f.call("GET", "/api/v1/status/fetch", Value::Null).await;
    let eneba = status["shops"]
        .as_array()
        .unwrap()
        .iter()
        .find(|shop| shop["source"] == "eneba")
        .unwrap();
    assert_eq!(eneba["backlog"]["products"], 0);
    assert_eq!(eneba["backlog"]["searches"], 0);
    let checks = format!("/api/v1/wishlist/{id}/checks");
    let (_, plan) = f.call("GET", &checks, Value::Null).await;
    let first = |plan: &Value| {
        let checks = plan["checks"].as_array().unwrap();
        checks
            .iter()
            .find(|c| c["link_id"] == link)
            .unwrap()
            .clone()
    };
    assert_eq!(
        (&first(&plan)["hold"], &first(&plan)["at"]),
        (&json!("wish"), &Value::Null)
    );
    // "Jetzt prüfen" of the paused wish runs and polls quickly.
    let (code, asked) = f
        .call("POST", &format!("{offers}/refresh"), Value::Null)
        .await;
    assert_eq!(code, StatusCode::ACCEPTED);
    // The product and the search of Eneba and of the Xbox Store (1.6.3).
    assert_eq!(asked, json!({"queued": 3, "recent": 0}));
    let (_, plan) = f.call("GET", &checks, Value::Null).await;
    assert_eq!(
        (&first(&plan)["hold"], &first(&plan)["requested"]),
        (&Value::Null, &json!(true))
    );
    assert!(first(&plan)["at"].as_i64().unwrap() <= plan["now"].as_i64().unwrap());
    // While a shop pauses, the request keeps its place until the shop answers again.
    let requested = "SELECT requested_at FROM shop_job WHERE link_id=?";
    sqlx::query("UPDATE shop_state SET retry_at=? WHERE source='eneba'")
        .bind(t + 7200)
        .execute(&pool)
        .await
        .unwrap();
    f.call("POST", &format!("{offers}/refresh"), Value::Null)
        .await;
    let at: i64 = sqlx::query_scalar(requested)
        .bind(link)
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(at, t + 7200);
    let (_, plan) = f.call("GET", &checks, Value::Null).await;
    assert_eq!(
        (&first(&plan)["at"], &first(&plan)["waits"]),
        (&json!(t + 7200), &json!("retry"))
    );
    // A product read just now is left out.
    sqlx::query("UPDATE shop_state SET retry_at=0 WHERE source='eneba'")
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("UPDATE shop_job SET requested_at=0")
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("UPDATE offer_link SET attempted_at=? WHERE id=?")
        .bind(t)
        .bind(link)
        .execute(&pool)
        .await
        .unwrap();
    let (_, asked) = f
        .call("POST", &format!("{offers}/refresh"), Value::Null)
        .await;
    assert_eq!(asked, json!({"queued": 2, "recent": 1}));
    sqlx::query("UPDATE offer_link SET attempted_at=NULL WHERE id=?")
        .bind(link)
        .execute(&pool)
        .await
        .unwrap();
    f.call("POST", &format!("{offers}/refresh"), Value::Null)
        .await;
    let (_, view) = f.call("GET", &offers, Value::Null).await;
    assert_eq!(view["links"][0]["queued"], true);
    assert_eq!(view["price_badge"]["refreshing"], true);
    // A job of the wish in progress counts as pending, the shop's retry pause holds the rest.
    sqlx::query("UPDATE shop_job SET requested_at=0")
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("UPDATE wishlist_item SET paused_at=NULL WHERE id=?")
        .bind(id)
        .execute(&pool)
        .await
        .unwrap();
    // The Xbox Store (1.5.0) searches the wish too; its pause holds its search the same way.
    sqlx::query("UPDATE shop_state SET retry_at=? WHERE source IN ('eneba','xbox')")
        .bind(t + 3600)
        .execute(&pool)
        .await
        .unwrap();
    let (_, data) = f.call("GET", badges, Value::Null).await;
    assert_eq!(state(&data[id]), (json!(false), json!(false)));
    sqlx::query("UPDATE shop_job SET lease_until=? WHERE link_id=?")
        .bind(t + 120)
        .bind(link)
        .execute(&pool)
        .await
        .unwrap();
    let (_, data) = f.call("GET", badges, Value::Null).await;
    assert_eq!(state(&data[id]), (json!(true), json!(false)));
}

/// A saved wish of game 1 with the given target country, and a pool on the fixture's database.
async fn wish_with_target(f: &Fixture, country: &str) -> (String, sqlx::SqlitePool, i64) {
    let (_, saved) = f
        .call(
            "POST",
            "/api/v1/wishlist",
            json!({"igdb_id":1,"platform_id":169}),
        )
        .await;
    let id = saved["item"]["id"].as_str().unwrap().to_string();
    set_target(f, country).await;
    let pool = sqlx::sqlite::SqlitePoolOptions::new()
        .max_connections(1)
        .connect_with(
            sqlx::sqlite::SqliteConnectOptions::new()
                .filename(f.config.data_dir.join("keyhunter.db")),
        )
        .await
        .unwrap();
    let t = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs() as i64;
    (id, pool, t)
}

async fn set_target(f: &Fixture, country: &str) {
    let (_, mut settings) = f.call("GET", "/api/v1/settings", Value::Null).await;
    settings["target_country"] = json!(country);
    assert_eq!(
        f.call("PUT", "/api/v1/settings", settings).await.0,
        StatusCode::OK
    );
}

/// A product link of the wish with the given shop data, observed at `at`; returns its id.
async fn add_product(
    pool: &sqlx::SqlitePool,
    id: &str,
    slug: &str,
    product: &Value,
    at: i64,
) -> i64 {
    sqlx::query_scalar("INSERT INTO offer_link(wish_id,source,url,latest,observed_at,attempted_at) VALUES(?,'eneba',?,?,?,?) RETURNING id")
        .bind(id)
        .bind(format!("https://www.eneba.com/de/xbox-example-{slug}-key"))
        .bind(product.to_string())
        .bind(at)
        .bind(at)
        .fetch_one(pool)
        .await
        .unwrap()
}

/// FUNC-02: with Austria as target country, price, 14-day trend and target-country history follow the same EU
/// market rule; up to 0.9.2 the trend stayed empty and the history had no points, because the shops are read in DE.
#[tokio::test]
async fn an_eu_target_country_gets_price_trend_and_history_alike_func02() {
    let f = Fixture::new().await;
    let (id, pool, t) = wish_with_target(&f, "AT").await;
    let product = json!({"id":"eu","name":"Example","title":"Example","platform_ids":[169],"key_game":true,"region":"Europe","allowed":["DE","AT"],"blocked":[],"purchase_country":"DE","offers":[{"id":"q","cents":2399,"seller":null}],"availability":"in_stock"});
    let link = add_product(&pool, &id, "europe", &product, t - 60).await;
    let offers = format!("/api/v1/wishlist/{id}/offers");
    assert_eq!(
        f.call(
            "PUT",
            &format!("{offers}/{link}"),
            json!({"decision":"confirmed"})
        )
        .await
        .0,
        StatusCode::NO_CONTENT
    );
    let fingerprint: String = sqlx::query_scalar("SELECT fingerprint FROM offer_link WHERE id=?")
        .bind(link)
        .fetch_one(&pool)
        .await
        .unwrap();
    // Observations store the activation of their market (DE); one with DE unclear still counts for AT.
    for (at, cents, activation) in [
        (t - 3 * 86400, 2599, "confirmed"),
        (t - 2 * 86400, 2499, "unknown"),
        (t - 60, 2399, "confirmed"),
    ] {
        sqlx::query("INSERT INTO price_observation(link_id,product_id,observed_at,market,fingerprint,offers,activation,availability) VALUES(?,'eu',?,'DE',?,?,?,'in_stock')")
            .bind(link).bind(at).bind(&fingerprint).bind(json!([{"id":"q","cents":cents,"seller":null}]).to_string()).bind(activation)
            .execute(&pool).await.unwrap();
    }
    let (_, badges) = f
        .call("GET", "/api/v1/wishlist/price-badges", Value::Null)
        .await;
    assert_eq!(badges[&id]["cents"], 2399, "the price counts in AT");
    let trend = badges[&id]["trend"].as_array().unwrap().clone();
    assert_eq!(
        trend.last().unwrap(),
        &json!(2399),
        "today's trend is the price"
    );
    assert!(trend.contains(&json!(2499)) && trend.contains(&json!(2599)));
    let (_, view) = f.call("GET", &offers, Value::Null).await;
    assert_eq!(view["best_base"], 2399);
    let preferred: Vec<i64> = view["histories"]["preferred"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|p| p["base_cents"].as_i64())
        .collect();
    assert_eq!(
        preferred,
        [2599, 2499, 2399],
        "the AT history has every point"
    );
    assert!(
        view.get("history").is_none(),
        "only `histories`; the raw copy is gone (CODE-05)"
    );
    // Not activatable in FR: no price, no trend, no history; outside the EU market (CH) neither.
    for country in ["FR", "CH"] {
        set_target(&f, country).await;
        let (_, badges) = f
            .call("GET", "/api/v1/wishlist/price-badges", Value::Null)
            .await;
        assert_eq!(badges[&id]["cents"], Value::Null, "{country}");
        assert_eq!(
            badges[&id]["trend"],
            json!(vec![Value::Null; 14]),
            "{country}"
        );
        let (_, view) = f.call("GET", &offers, Value::Null).await;
        assert!(
            view["histories"]["preferred"]
                .as_array()
                .unwrap()
                .iter()
                .all(|p| p["base_cents"].is_null()),
            "{country}"
        );
    }
    // DE keeps the activation each observation stored for DE.
    set_target(&f, "DE").await;
    let (_, badges) = f
        .call("GET", "/api/v1/wishlist/price-badges", Value::Null)
        .await;
    assert_eq!(badges[&id]["cents"], 2399);
    assert!(
        !badges[&id]["trend"]
            .as_array()
            .unwrap()
            .contains(&json!(2499))
    );
}

/// FUNC-04: an account (or a PC-only product) cannot be confirmed by hand, the review says why, and one a 0.9.2
/// owner already confirmed stays confirmed but never counts as a key price.
#[tokio::test]
async fn accounts_never_count_as_key_prices_even_confirmed_by_hand_func04() {
    let f = Fixture::new().await;
    let (id, pool, t) = wish_with_target(&f, "DE").await;
    let account = json!({"id":"acc","name":"Example Xbox Live Account","title":"Example","platform_ids":[169],"key_game":false,"region":"Global","allowed":["DE"],"blocked":[],"purchase_country":"DE","offers":[{"id":"q","cents":300,"seller":null}],"availability":"in_stock"});
    let pc = json!({"id":"pc","name":"Example PC Key","title":"Example","platform_ids":[],"key_game":true,"region":"Global","allowed":["DE"],"blocked":[],"purchase_country":"DE","offers":[{"id":"q","cents":400,"seller":null}],"availability":"in_stock"});
    let offers = format!("/api/v1/wishlist/{id}/offers");
    for (slug, product, reason) in [("account", &account, "key_type"), ("pc", &pc, "platform")] {
        let link = add_product(&pool, &id, slug, product, t - 60).await;
        let (_, view) = f.call("GET", &offers, Value::Null).await;
        let row = view["links"]
            .as_array()
            .unwrap()
            .iter()
            .find(|l| l["id"] == link)
            .unwrap()
            .clone();
        assert_eq!(row["can_confirm"], false);
        assert_eq!(row["manual_allowed"], false, "{slug}");
        assert_eq!(row["mismatch"], json!([reason]), "{slug}");
        let (status, body) = f
            .call(
                "PUT",
                &format!("{offers}/{link}"),
                json!({"decision":"confirmed","manual":true}),
            )
            .await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{slug}");
        assert!(body["error"].as_str().unwrap().contains("kein Xbox-Key"));
        // Confirmed by hand before 0.9.3: the mapping stays, its price does not count anywhere.
        sqlx::query(
            "UPDATE offer_link SET review='confirmed',fingerprint=?,manual_match=1 WHERE id=?",
        )
        .bind(fingerprint(product))
        .bind(link)
        .execute(&pool)
        .await
        .unwrap();
    }
    let (_, view) = f.call("GET", &offers, Value::Null).await;
    for row in view["links"].as_array().unwrap() {
        assert_eq!(row["review"], "confirmed");
        assert_eq!(row["eligible"], false);
        assert_eq!(row["current"], false);
        assert!(
            row["reasons"]
                .as_array()
                .unwrap()
                .contains(&json!("not_a_key"))
        );
    }
    assert_eq!(view["best_base"], Value::Null);
    assert_eq!(view["last_known"], Value::Null);
    let (_, badges) = f
        .call("GET", "/api/v1/wishlist/price-badges", Value::Null)
        .await;
    assert_eq!(badges[&id]["cents"], Value::Null);
    assert_eq!(badges[&id]["world"], Value::Null);
    assert_eq!(badges[&id]["trend"], json!(vec![Value::Null; 14]));
}

/// The fingerprint a confirmation of `product` stores (`Product::fingerprint`: id, key type, platforms, add-on).
fn fingerprint(product: &Value) -> String {
    use sha2::Digest;
    let mut identity = json!([
        2,
        product["id"],
        product["key_game"],
        product["platform_ids"]
    ]);
    if product["addon"] == true {
        identity.as_array_mut().unwrap().push("addon".into());
    }
    hex::encode(sha2::Sha256::digest(identity.to_string().as_bytes()))
}

/// FUNC-11: the wishlist and the tab Angebote count offers with one rule (valid seller prices of confirmed products
/// of active shops); up to 0.9.2 the list also counted invalid prices and products the shop had replaced.
#[tokio::test]
async fn the_list_and_the_offers_tab_count_the_same_offers_func11() {
    let f = Fixture::new().await;
    let (id, pool, t) = wish_with_target(&f, "DE").await;
    let product = |key: &str, offers: Value| json!({"id":key,"name":"Example","title":"Example","platform_ids":[169],"key_game":true,"region":"Global","allowed":["DE"],"blocked":[],"purchase_country":"DE","offers":offers,"availability":"in_stock"});
    let offers = format!("/api/v1/wishlist/{id}/offers");
    let confirmed = product(
        "a",
        json!([{"id":"1","cents":1500,"seller":null},{"id":"2","cents":0,"seller":null},{"id":"3","cents":1700,"seller":"x"}]),
    );
    let link = add_product(&pool, &id, "a", &confirmed, t - 60).await;
    f.call(
        "PUT",
        &format!("{offers}/{link}"),
        json!({"decision":"confirmed"}),
    )
    .await;
    // Confirmed once, but the shop now puts another product behind the link: to be checked again.
    let replaced = add_product(
        &pool,
        &id,
        "b",
        &product("b", json!([{"id":"1","cents":900,"seller":null}])),
        t - 60,
    )
    .await;
    f.call(
        "PUT",
        &format!("{offers}/{replaced}"),
        json!({"decision":"confirmed"}),
    )
    .await;
    sqlx::query("UPDATE offer_link SET latest=json_set(latest,'$.id','other') WHERE id=?")
        .bind(replaced)
        .execute(&pool)
        .await
        .unwrap();
    add_product(
        &pool,
        &id,
        "c",
        &product("c", json!([{"id":"1","cents":800,"seller":null}])),
        t - 60,
    )
    .await;
    let (_, view) = f.call("GET", &offers, Value::Null).await;
    let shown: usize = view["links"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|l| l["review"] == "confirmed" && l["enabled"] == true)
        .map(|l| l["quotes"].as_array().unwrap().len())
        .sum();
    assert_eq!(shown, 2);
    assert_eq!(view["offer_count"], 2);
    let (_, items) = f.call("GET", "/api/v1/wishlist", Value::Null).await;
    assert_eq!(items[0]["offer_count"], 2, "was 4 up to 0.9.2");
}

/// FUNC-05 and the data the offers, badges and cart give the pages for their actions (FUNC-03, RESP-11, RESP-14):
/// the state of each offer's data, whether it is a current price of any region and whether it fits the target
/// country, and how long it stays current.
#[tokio::test]
async fn offers_say_how_current_they_are_and_whether_they_fit_the_target_country() {
    let f = Fixture::new().await;
    let (id, pool, t) = wish_with_target(&f, "DE").await;
    let product = |key: &str, allowed: Value, cents: i64| json!({"id":key,"name":"Example","title":"Example","platform_ids":[169],"key_game":true,"region":if key=="in"{"India"}else{"Global"},"allowed":allowed,"blocked":[],"purchase_country":"DE","offers":[{"id":"q","cents":cents,"seller":null}],"availability":"in_stock"});
    let offers = format!("/api/v1/wishlist/{id}/offers");
    // Checked every three days: 30 hours after the check the price still counts (up to 0.9.2: stale after 24 h).
    sqlx::query("UPDATE source_settings SET poll_interval_seconds=259200 WHERE id='eneba'")
        .execute(&pool)
        .await
        .unwrap();
    let home = add_product(
        &pool,
        &id,
        "de",
        &product("de", json!(["DE"]), 2890),
        t - 30 * 3600,
    )
    .await;
    let india = add_product(&pool, &id, "in", &product("in", json!([]), 1290), t - 60).await;
    let failed = add_product(
        &pool,
        &id,
        "eu",
        &product("eu", json!(["DE"]), 2990),
        t - 60,
    )
    .await;
    for link in [home, india, failed] {
        sqlx::query("INSERT INTO shop_job(source,link_id,due) VALUES('eneba',?,?)")
            .bind(link)
            .bind(t + 86400)
            .execute(&pool)
            .await
            .unwrap();
        f.call(
            "PUT",
            &format!("{offers}/{link}"),
            json!({"decision":"confirmed"}),
        )
        .await;
    }
    sqlx::query("UPDATE offer_link SET last_error='network' WHERE id=?")
        .bind(failed)
        .execute(&pool)
        .await
        .unwrap();
    let (_, view) = f.call("GET", &offers, Value::Null).await;
    let row = |link: i64| {
        view["links"]
            .as_array()
            .unwrap()
            .iter()
            .find(|l| l["id"] == link)
            .unwrap()
            .clone()
    };
    let home_row = row(home);
    assert_eq!(home_row["data_state"], "current");
    assert_eq!(home_row["stale"], false);
    assert_eq!(home_row["eligible"], true);
    assert_eq!(home_row["fresh_until"], t - 30 * 3600 + 6 * 86400);
    assert_eq!(home_row["current"], true);
    assert_eq!(home_row["fits_target"], true);
    let india_row = row(india);
    assert_eq!(india_row["current"], true, "a current price of its region");
    assert_eq!(india_row["fits_target"], false, "not safe to buy for DE");
    let failed_row = row(failed);
    assert_eq!(failed_row["data_state"], "failed");
    assert_eq!(failed_row["current"], false);
    assert_eq!(failed_row["fits_target"], true);
    assert_eq!(view["best_base"], 2890);
    let (_, badges) = f
        .call("GET", "/api/v1/wishlist/price-badges", Value::Null)
        .await;
    assert_eq!(badges[&id]["cents"], 2890);
    assert_eq!(badges[&id]["stale"], false);
    assert_eq!(badges[&id]["world"]["cents"], 1290);
    assert_eq!(badges[&id]["world"]["fits_target"], false);
    assert_eq!(badges[&id]["world"]["activation"], "unknown");
    f.call("POST", "/api/v1/cart", json!({"wish_id":id})).await;
    let (_, cart) = f.call("GET", "/api/v1/cart", Value::Null).await;
    let shop = &cart[0]["offers"]["eneba"];
    assert_eq!(shop["home"]["cents"], 2890);
    assert_eq!(shop["home"]["fits_target"], true);
    assert_eq!(shop["home"]["activation"], "confirmed");
    assert_eq!(shop["world"]["cents"], 1290);
    assert_eq!(shop["world"]["fits_target"], false);
    assert_eq!(shop["world"]["activation"], "unknown");
    // Twice the interval later the price is stale, like every other view says.
    sqlx::query("UPDATE offer_link SET observed_at=? WHERE id=?")
        .bind(t - 7 * 86400)
        .bind(home)
        .execute(&pool)
        .await
        .unwrap();
    let (_, view) = f.call("GET", &offers, Value::Null).await;
    let home_row = view["links"]
        .as_array()
        .unwrap()
        .iter()
        .find(|l| l["id"] == home)
        .unwrap()
        .clone();
    assert_eq!(home_row["data_state"], "stale");
    assert_eq!(home_row["stale"], true);
    assert_eq!(view["best_base"], Value::Null);
    let (_, badges) = f
        .call("GET", "/api/v1/wishlist/price-badges", Value::Null)
        .await;
    assert_eq!(badges[&id]["stale"], true);
}

/// CODE-08: `/counts` gives the navigation the numbers of the four lists without building them: wishes, cart entries
/// of wishes, library entries and enabled alarms of wishes.
#[tokio::test]
async fn counts_match_the_lists_of_the_navigation_code08() {
    let f = Fixture::new().await;
    set_target(&f, "DE").await;
    let mut ids = vec![];
    for body in [
        json!({"igdb_id":1,"platform_id":169,"confirm_owned":true}),
        json!({"igdb_id":6,"platform_id":169,"confirm_owned":true}),
        json!({"manual_title":"Handeintrag","platform_id":49}),
    ] {
        let (status, saved) = f.call("POST", "/api/v1/wishlist", body).await;
        assert!(status.is_success(), "{saved}");
        ids.push(saved["item"]["id"].as_str().unwrap().to_string());
    }
    for id in &ids[..2] {
        f.call("POST", "/api/v1/cart", json!({ "wish_id": id }))
            .await;
    }
    for (id, enabled) in [(&ids[0], true), (&ids[1], false), (&ids[2], true)] {
        let path = format!("/api/v1/wishlist/{id}/alert");
        let rule = json!({"mode":"low","basis":"base","target_cents":null,"enabled":enabled});
        assert_eq!(f.call("PUT", &path, rule).await.0, StatusCode::NO_CONTENT);
    }
    // Bought: into the library, out of the cart; its alarm no longer counts.
    let path = format!("/api/v1/wishlist/{}/purchase", ids[0]);
    assert!(f.call("POST", &path, json!({})).await.0.is_success());
    let (status, counts) = f.call("GET", "/api/v1/counts", Value::Null).await;
    assert_eq!(status, StatusCode::OK);
    let mut lengths = vec![];
    for path in ["/api/v1/wishlist", "/api/v1/cart", "/api/v1/library"] {
        lengths.push(
            f.call("GET", path, Value::Null)
                .await
                .1
                .as_array()
                .unwrap()
                .len(),
        );
    }
    let (_, alerts) = f.call("GET", "/api/v1/alerts", Value::Null).await;
    let enabled = alerts["rules"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|rule| rule["enabled"] == true)
        .count();
    assert_eq!(
        counts,
        json!({
            "wishlist": lengths[0],
            "cart": lengths[1],
            "library": lengths[2],
            "alerts": enabled,
            "reviews": 0,
        })
    );
    assert_eq!(
        counts,
        json!({"wishlist": 2, "cart": 1, "library": 1, "alerts": 1, "reviews": 0})
    );
}

/// Phase E: a client that leaves while the editions are prepared (navigation, reload) must not leave the lease behind;
/// before 1.0 the dropped request kept it, and the game showed "Editionen werden vorbereitet …" for three minutes.
#[tokio::test]
async fn a_dropped_edition_request_still_finishes_and_releases_the_lease() {
    let f = Fixture::new().await;
    let (_, saved) = f
        .call(
            "POST",
            "/api/v1/wishlist",
            json!({"igdb_id":1,"platform_id":169}),
        )
        .await;
    let id = saved["item"]["id"].as_str().unwrap();
    let path = format!("/api/v1/wishlist/{id}/editions");
    f.provider.slow_editions.store(true, Ordering::SeqCst);
    let left = tokio::time::timeout(
        std::time::Duration::from_millis(100),
        f.call("POST", &path, json!({})),
    )
    .await;
    assert!(left.is_err(), "the client left before the catalog answered");
    let pool = sqlx::SqlitePool::connect_with(
        sqlx::sqlite::SqliteConnectOptions::new().filename(f.config.data_dir.join("keyhunter.db")),
    )
    .await
    .unwrap();
    let scan = || async {
        sqlx::query_as::<_, (i64, Option<i64>)>(
            "SELECT lease_until,checked_at FROM edition_scan WHERE wish_id=?",
        )
        .bind(id)
        .fetch_one(&pool)
        .await
        .unwrap()
    };
    assert!(scan().await.0 > 0, "the request claimed the preparation");
    let mut finished = false;
    for _ in 0..60 {
        let (lease, checked) = scan().await;
        if lease == 0 && checked.is_some() {
            finished = true;
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    assert!(finished, "the preparation finished without the client");
    let (_, prepared) = f.call("GET", &path, Value::Null).await;
    assert_eq!(prepared["preparing"], false);
    assert_eq!(prepared["items"].as_array().unwrap().len(), 2);
}

/// 1.3.0: own tags of a wish (created by name, renamed, coloured, deleted), the priority of a wish, both in the
/// wishlist and taken over by the import of the export file.
#[tokio::test]
async fn wishes_carry_own_tags_and_a_priority_that_the_import_restores() {
    let f = Fixture::new().await;
    let (_, saved) = f
        .call(
            "POST",
            "/api/v1/wishlist",
            json!({"manual_title":"Tagspiel","platform_id":169}),
        )
        .await;
    let id = saved["item"]["id"].as_str().unwrap().to_string();
    assert_eq!(saved["item"]["priority"], "normal");
    assert_eq!(saved["item"]["tags"], json!([]));

    // Tags by name: new names become tags (palette colours in order), the same name in another case is one tag, also
    // beyond ASCII ("SPÄTER" is "Später").
    let tags = format!("/api/v1/wishlist/{id}/tags");
    let (code, item) = f
        .call(
            "PATCH",
            &tags,
            json!({"add":["  Koop  spiel ", "Später", "koop SPIEL"]}),
        )
        .await;
    assert_eq!(code, StatusCode::OK, "{item}");
    let (code, item) = f.call("PATCH", &tags, json!({"add":["SPÄTER"]})).await;
    assert_eq!(code, StatusCode::OK, "{item}");
    let names: Vec<&str> = item["tags"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["name"].as_str().unwrap())
        .collect();
    assert_eq!(names, ["Koop spiel", "Später"]);
    assert_eq!(item["tags"][0]["color"], "blue");
    assert_eq!(item["tags"][1]["color"], "teal");
    let (_, list) = f.call("GET", "/api/v1/wishlist", Value::Null).await;
    assert_eq!(list[0]["tags"], item["tags"]);
    for bad in [
        json!({"add":[""]}),
        json!({"add":["x".repeat(31)]}),
        json!({"add":(0..9).map(|n| format!("t{n}")).collect::<Vec<_>>()}),
        json!({"add":(0..11).map(|n| format!("t{n}")).collect::<Vec<_>>()}),
    ] {
        assert_eq!(f.call("PATCH", &tags, bad).await.0, StatusCode::BAD_REQUEST);
    }
    // The refused tags were not created half (nine more would be eleven on the game).
    let (_, all) = f.call("GET", "/api/v1/tags", Value::Null).await;
    assert_eq!(all.as_array().unwrap().len(), 2, "{all}");
    assert_eq!(all[0]["count"], 1);

    // Rename and recolour; a name taken by another tag and an unknown colour are refused.
    let koop = all[0]["id"].as_i64().unwrap();
    let (code, tag) = f
        .call(
            "PUT",
            &format!("/api/v1/tags/{koop}"),
            json!({"name":"Koop","color":"pink"}),
        )
        .await;
    assert_eq!(
        (code, tag["name"].as_str(), tag["color"].as_str()),
        (StatusCode::OK, Some("Koop"), Some("pink"))
    );
    assert_eq!(
        f.call(
            "PUT",
            &format!("/api/v1/tags/{koop}"),
            json!({"name":"später"})
        )
        .await
        .0,
        StatusCode::CONFLICT
    );
    assert_eq!(
        f.call(
            "PUT",
            &format!("/api/v1/tags/{koop}"),
            json!({"name":"Koop","color":"red"})
        )
        .await
        .0,
        StatusCode::BAD_REQUEST
    );
    assert_eq!(
        f.call("POST", "/api/v1/tags", json!({"name":"KOOP"}))
            .await
            .0,
        StatusCode::CONFLICT
    );
    let (code, created) = f
        .call(
            "POST",
            "/api/v1/tags",
            json!({"name":"Rennspiel","color":"green"}),
        )
        .await;
    assert_eq!(
        (code, created["count"].as_i64()),
        (StatusCode::CREATED, Some(0))
    );
    assert_eq!(
        f.call("POST", "/api/v1/tags", json!({"name":"RENNSPIEL"}))
            .await
            .0,
        StatusCode::CONFLICT
    );

    // A page that still shows the old name adds another tag: the renamed tag stays, the old name does not come back;
    // a tag is taken off by its id.
    let (code, item) = f.call("PATCH", &tags, json!({"add":["Rennspiel"]})).await;
    assert_eq!(code, StatusCode::OK, "{item}");
    let (_, item) = f
        .call("PATCH", &tags, json!({"remove":[created["id"]]}))
        .await;
    assert_eq!(
        item["tags"]
            .as_array()
            .unwrap()
            .iter()
            .map(|t| t["name"].as_str().unwrap())
            .collect::<Vec<_>>(),
        ["Koop", "Später"]
    );
    let (_, all_now) = f.call("GET", "/api/v1/tags", Value::Null).await;
    assert_eq!(
        all_now.as_array().unwrap().len(),
        3,
        "no „Koop spiel“ again: {all_now}"
    );
    // 1.3.1: existing tags are given by id; an id that is gone (deleted elsewhere) is ignored and creates nothing.
    let (code, item) = f
        .call("PATCH", &tags, json!({"add_ids":[created["id"], 999_999]}))
        .await;
    assert_eq!(code, StatusCode::OK, "{item}");
    assert_eq!(item["tags"].as_array().unwrap().len(), 3, "{item}");
    let (_, all_now) = f.call("GET", "/api/v1/tags", Value::Null).await;
    assert_eq!(all_now.as_array().unwrap().len(), 3, "{all_now}");
    let (_, item) = f
        .call("PATCH", &tags, json!({"remove":[created["id"]]}))
        .await;
    assert_eq!(item["tags"].as_array().unwrap().len(), 2, "{item}");

    // Priority: unknown values refused, the change is logged and shown.
    let priority = format!("/api/v1/wishlist/{id}/priority");
    assert_eq!(
        f.call("PUT", &priority, json!({"priority":"high"})).await.0,
        StatusCode::BAD_REQUEST
    );
    let (code, item) = f.call("PUT", &priority, json!({"priority":"lowest"})).await;
    assert_eq!(
        (code, item["priority"].as_str()),
        (StatusCode::OK, Some("lowest"))
    );
    let (_, log) = f.call("GET", "/api/v1/log?q=Tagspiel", Value::Null).await;
    assert_eq!(
        log["entries"][0]["message"],
        "„Tagspiel“: Priorität sehr niedrig (achtmal so lange Abstände)"
    );
    assert_eq!(
        f.call(
            "PUT",
            "/api/v1/wishlist/unknown/priority",
            json!({"priority":"low"})
        )
        .await
        .0,
        StatusCode::NOT_FOUND
    );

    // Deleting a tag takes it off every wish.
    let later = all[1]["id"].as_i64().unwrap();
    assert_eq!(
        f.call("DELETE", &format!("/api/v1/tags/{later}"), Value::Null)
            .await
            .0,
        StatusCode::NO_CONTENT
    );
    let (_, list) = f.call("GET", "/api/v1/wishlist", Value::Null).await;
    assert_eq!(
        list[0]["tags"],
        json!([{"id":koop,"name":"Koop","color":"pink"}])
    );

    // A deleted tag's id is never given to a new one.
    let (_, again) = f
        .call("POST", "/api/v1/tags", json!({"name":"Später"}))
        .await;
    assert!(again["id"].as_i64().unwrap() > later, "{again}");
    f.call(
        "DELETE",
        &format!("/api/v1/tags/{}", again["id"]),
        Value::Null,
    )
    .await;

    // The import: a new wish gets priority and tags of the file; a wish already on the list only gets the tags in
    // addition and keeps its priority; a wrong tag is left out, the others and the entry still count. The preview
    // (dry run) reports the same and changes nothing.
    let file = json!([
        {"title":"Importspiel","platform":"Xbox Series X|S","igdb_id":null,"priority":"low","tags":["Koop","Neu"]},
        {"title":"Tagspiel","platform":"Xbox Series X|S","igdb_id":null,"priority":"normal","tags":["Später"]},
        {"title":"Drittes","platform":"Xbox Series X|S","igdb_id":null,"tags":["x".repeat(40), "Gut"]}
    ]);
    let (code, preview) = f
        .call(
            "POST",
            "/api/v1/wishlist/import",
            json!({"version":1,"items":file,"dry_run":true}),
        )
        .await;
    assert_eq!(code, StatusCode::OK, "{preview}");
    assert_eq!(preview["counts"]["added"], 2, "{preview}");
    let (_, list) = f.call("GET", "/api/v1/wishlist", Value::Null).await;
    assert_eq!(list.as_array().unwrap().len(), 1);
    assert_eq!(
        list[0]["tags"],
        json!([{"id":koop,"name":"Koop","color":"pink"}])
    );
    let (_, all_now) = f.call("GET", "/api/v1/tags", Value::Null).await;
    assert_eq!(all_now.as_array().unwrap().len(), 2, "{all_now}");
    let (code, report) = f
        .call(
            "POST",
            "/api/v1/wishlist/import",
            json!({"version":1,"items":file}),
        )
        .await;
    assert_eq!(code, StatusCode::OK, "{report}");
    assert_eq!(
        (
            report["counts"]["added"].as_i64(),
            report["counts"]["existing"].as_i64()
        ),
        (Some(2), Some(1)),
        "{report}"
    );
    let (_, list) = f.call("GET", "/api/v1/wishlist", Value::Null).await;
    let by = |title: &str| {
        list.as_array()
            .unwrap()
            .iter()
            .find(|i| i["manual_title"] == title)
            .unwrap()
            .clone()
    };
    let tag_names = |item: &Value| {
        item["tags"]
            .as_array()
            .unwrap()
            .iter()
            .map(|t| t["name"].as_str().unwrap().to_string())
            .collect::<Vec<_>>()
    };
    assert_eq!(
        (
            by("Importspiel")["priority"].as_str(),
            tag_names(&by("Importspiel"))
        ),
        (Some("low"), vec!["Koop".to_string(), "Neu".into()])
    );
    assert_eq!(
        (
            by("Tagspiel")["priority"].as_str(),
            tag_names(&by("Tagspiel"))
        ),
        (Some("lowest"), vec!["Koop".to_string(), "Später".into()])
    );
    assert_eq!(tag_names(&by("Drittes")), vec!["Gut".to_string()]);
}

/// 1.3.0: an order of the wishlist columns saved before the column "Bestpreis" gets it right after "Preis VPN", and a
/// page of an older version that still sends eight columns can save.
#[tokio::test]
async fn an_older_column_order_gets_the_best_price_column_after_preis_vpn() {
    let f = Fixture::new().await;
    let pool = sqlx::SqlitePool::connect_with(
        sqlx::sqlite::SqliteConnectOptions::new().filename(f.config.data_dir.join("keyhunter.db")),
    )
    .await
    .unwrap();
    sqlx::query("UPDATE app_settings SET wishlist_columns='open,game,world,price,save,target,status,trend' WHERE id=1")
        .execute(&pool)
        .await
        .unwrap();
    let (_, mut settings) = f.call("GET", "/api/v1/settings", Value::Null).await;
    let upgraded = json!([
        "open", "game", "world", "best", "price", "save", "target", "status", "trend"
    ]);
    assert_eq!(settings["wishlist_columns"], upgraded);
    settings["wishlist_columns"] = json!([
        "game", "price", "world", "save", "target", "status", "trend", "open"
    ]);
    let (code, saved) = f.call("PUT", "/api/v1/settings", settings).await;
    assert_eq!(code, StatusCode::OK);
    assert_eq!(
        saved["wishlist_columns"],
        json!([
            "game", "price", "world", "best", "save", "target", "status", "trend", "open"
        ])
    );
}

/// 1.6.1, the page "Prüfen": every open mapping of every wish in one list, by the rule of the tab Zuordnungen, and the
/// same number in the navigation.
#[tokio::test]
async fn reviews_list_every_open_mapping_until_it_is_decided_161() {
    let f = Fixture::new().await;
    let (id, pool, t) = wish_with_target(&f, "DE").await;
    let (_, other) = f
        .call(
            "POST",
            "/api/v1/wishlist",
            json!({"manual_title":"Another Game","platform_id":169}),
        )
        .await;
    let other = other["item"]["id"].as_str().unwrap().to_string();
    let product = |key: &str, title: &str| json!({"id":key,"name":format!("{title} Xbox Live Key"),"title":title,"platform_ids":[169],"key_game":true,"region":"Global","allowed":["DE"],"blocked":[],"purchase_country":"DE","offers":[{"id":"1","cents":1500,"seller":null},{"id":"2","cents":1200,"seller":null}],"availability":"in_stock"});
    let reviews = || async {
        let (status, view) = f.call("GET", "/api/v1/reviews", Value::Null).await;
        assert_eq!(status, StatusCode::OK, "{view}");
        let (_, counts) = f.call("GET", "/api/v1/counts", Value::Null).await;
        assert_eq!(counts["reviews"], view["items"].as_array().unwrap().len());
        view
    };
    let ids = |view: &Value| -> Vec<i64> {
        view["items"]
            .as_array()
            .unwrap()
            .iter()
            .map(|item| item["id"].as_i64().unwrap())
            .collect()
    };
    assert_eq!(reviews().await["items"], json!([]));

    let plain = add_product(&pool, &id, "plain", &product("a", "Example"), t - 60).await;
    let deluxe = add_product(
        &pool,
        &id,
        "deluxe",
        &product("b", "Example Deluxe"),
        t - 60,
    )
    .await;
    let twice = add_product(&pool, &other, "plain", &product("a", "Example"), t - 60).await;
    let set_aside = add_product(&pool, &id, "aside", &product("c", "Example"), t - 60).await;
    sqlx::query("UPDATE offer_link SET review='rejected' WHERE id=?")
        .bind(set_aside)
        .execute(&pool)
        .await
        .unwrap();
    // No product data yet: only counted.
    sqlx::query("INSERT INTO offer_link(wish_id,source,url) VALUES(?,'eneba','https://www.eneba.com/de/xbox-example-empty-key-global')")
        .bind(&id)
        .execute(&pool)
        .await
        .unwrap();
    let view = reviews().await;
    assert_eq!(ids(&view), [twice, plain, deluxe], "by game name: {view}");
    assert_eq!(view["waiting"], 1);
    assert_eq!(view["target_country"], "DE");
    let item = &view["items"][1];
    assert_eq!(item["wish_id"], id);
    assert_eq!(item["game"], "Example");
    assert_eq!(item["platform_id"], 169);
    assert_eq!(item["cents"], 1200);
    assert_eq!(item["review"], "pending");
    assert_eq!(item["can_confirm"], true);
    assert_eq!(item["manual_allowed"], true);
    assert_eq!(item["product"]["activation"], "confirmed");
    assert_eq!(item["assigned_elsewhere"][0]["wish_id"], other);
    assert!(item["url"].as_str().unwrap().starts_with("https://"));
    assert_eq!(view["items"][2]["mismatch"], json!(["title"]));
    assert_eq!(view["items"][2]["assigned_elsewhere"], json!([]));

    // The decisions of the tab: confirmed, confirmed by hand, set aside.
    let decide = |wish: &str, link: i64, body: Value| {
        let path = format!("/api/v1/wishlist/{wish}/offers/{link}");
        let f = &f;
        async move { f.call("PUT", &path, body).await.0 }
    };
    let confirm = json!({"decision":"confirmed"});
    assert_eq!(
        decide(&id, deluxe, confirm.clone()).await,
        StatusCode::CONFLICT
    );
    assert_eq!(
        decide(&id, deluxe, json!({"decision":"confirmed","manual":true})).await,
        StatusCode::NO_CONTENT
    );
    assert_eq!(decide(&id, plain, confirm).await, StatusCode::NO_CONTENT);
    let view = reviews().await;
    assert_eq!(
        ids(&view),
        [twice, plain],
        "still held by two games: {view}"
    );
    assert_eq!(view["items"][1]["review"], "confirmed");
    assert_eq!(
        decide(&other, twice, json!({"decision":"rejected"})).await,
        StatusCode::NO_CONTENT
    );
    assert_eq!(reviews().await["items"], json!([]));

    // Renamed by the shop since: open again, until the new title is accepted.
    sqlx::query("UPDATE offer_link SET latest=json_set(latest,'$.name','New name') WHERE id=?")
        .bind(plain)
        .execute(&pool)
        .await
        .unwrap();
    let view = reviews().await;
    assert_eq!(ids(&view), [plain]);
    assert_eq!(
        view["items"][0]["renamed"],
        json!({"from":"Example Xbox Live Key","to":"New name"})
    );
    // A switched-off shop and a bought game leave nothing to check.
    sqlx::query("UPDATE source_settings SET enabled=0 WHERE id='eneba'")
        .execute(&pool)
        .await
        .unwrap();
    assert_eq!(reviews().await["items"], json!([]));
}

/// 1.6.1, Abrufstatus: a shop that answers without readable prices is reported from the third product on, with the time
/// of the last readable price; one readable price ends the warning.
#[tokio::test]
async fn a_shop_without_readable_prices_is_reported_161() {
    let f = Fixture::new().await;
    let (id, pool, t) = wish_with_target(&f, "DE").await;
    let run = |link: i64, outcome: &'static str, detail: Option<&'static str>| {
        let pool = pool.clone();
        async move {
            sqlx::query("INSERT INTO job_run(source,kind,link_id,started_at,duration_ms,outcome,detail) VALUES('eneba','product',?,?,1,?,?)")
                .bind(link)
                .bind(t - 30)
                .bind(outcome)
                .bind(detail)
                .execute(&pool)
                .await
                .unwrap();
        }
    };
    let warning = || async {
        let (_, status) = f.call("GET", "/api/v1/status/fetch", Value::Null).await;
        let shops = status["shops"].as_array().unwrap();
        for shop in shops {
            assert!(
                shop["source"] == "eneba" || shop["unreadable"].is_null(),
                "{shop}"
            );
        }
        shops.iter().find(|shop| shop["source"] == "eneba").unwrap()["unreadable"].clone()
    };
    let mut links = vec![];
    for key in ["a", "b", "c", "d", "never"] {
        let product = json!({"id":key,"name":"Example","title":"Example","platform_ids":[169],"key_game":true,"region":"Global","allowed":["DE"],"blocked":[],"purchase_country":"DE","offers":[],"availability":"unknown"});
        let link = add_product(&pool, &id, key, &product, t - 60).await;
        sqlx::query("DELETE FROM price_observation WHERE link_id=?")
            .bind(link)
            .execute(&pool)
            .await
            .unwrap();
        if key != "never" {
            sqlx::query("INSERT INTO price_observation(link_id,product_id,observed_at,market,fingerprint,offers,activation,availability) VALUES(?,?,?,'DE',?,'[{\"id\":\"q\",\"cents\":1500}]','confirmed','in_stock')")
                .bind(link).bind(key).bind(t - 7200 - link).bind(key).execute(&pool).await.unwrap();
        }
        links.push(link);
    }
    run(links[0], "ok", Some("1500 ct")).await;
    run(links[1], "ok", Some("unknown")).await;
    run(links[1], "ok", Some("unknown")).await;
    run(links[2], "invalid_response", None).await;
    // Never had a price, a network error, sold out: none of them says anything about the page format.
    run(links[4], "ok", Some("unknown")).await;
    run(links[3], "network", None).await;
    run(links[3], "ok", Some("sold_out")).await;
    assert_eq!(warning().await, Value::Null, "two products");
    run(links[3], "invalid_response", None).await;
    assert_eq!(
        warning().await,
        json!({"affected": 3, "products": 4, "since": t - 7200 - links[0]})
    );
    run(links[0], "ok", Some("1500 ct")).await;
    assert_eq!(warning().await, Value::Null, "readable again");
}

/// Polls the check of the parts until the catalog was read.
async fn parts_read(f: &Fixture, id: &str) -> Value {
    for _ in 0..200 {
        let (status, view) = f
            .call("GET", &format!("/api/v1/wishlist/{id}/parts"), Value::Null)
            .await;
        assert_eq!(status, StatusCode::OK);
        if view["status"] != "reading" {
            return view;
        }
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    panic!("the contents were not read");
}

/// 1.7.0 "Einzelkauf prüfen": the contents of an edition with the prices of each, hidden from every list, and the
/// contents the owner does not need stay marked.
#[tokio::test]
async fn an_edition_is_compared_with_its_parts_on_request_170() {
    let f = Fixture::new().await;
    let (id, pool, t) = wish_with_target(&f, "DE").await;
    f.call("DELETE", &format!("/api/v1/wishlist/{id}"), Value::Null)
        .await;
    let (_, saved) = f
        .call(
            "POST",
            "/api/v1/wishlist",
            json!({"igdb_id":2,"platform_id":169}),
        )
        .await;
    let id = saved["item"]["id"].as_str().unwrap().to_owned();
    let path = format!("/api/v1/wishlist/{id}/parts");
    let (status, none) = f.call("GET", &path, Value::Null).await;
    assert_eq!(
        (status, &none["status"], &none["parts"]),
        (StatusCode::OK, &json!("none"), &json!([]))
    );
    assert_eq!(
        f.call(
            "PUT",
            &format!("{path}/skipped"),
            json!({"ids":["EXAMPLEBOWL0"]})
        )
        .await
        .0,
        StatusCode::CONFLICT,
        "nothing to set aside before the first check"
    );
    for url in [
        "https://www.xbox.com/de-DE/games/all-games",
        "https://shop.example/x",
    ] {
        assert_eq!(
            f.call("POST", &path, json!({"url":url})).await.0,
            StatusCode::BAD_REQUEST
        );
    }

    let (status, _) = f.call("POST", &path, json!({})).await;
    assert_eq!(status, StatusCode::ACCEPTED);
    let view = parts_read(&f, &id).await;
    assert_eq!(view["status"], "ready", "{view}");
    assert_eq!(view["product"]["title"], "Example Premium");
    assert_eq!(
        view["product"]["url"],
        "https://www.xbox.com/games/store/-/EXAMPLEGOLD0"
    );
    let rows: Vec<(&str, &Value, bool)> = view["parts"]
        .as_array()
        .unwrap()
        .iter()
        .map(|part| {
            (
                part["id"].as_str().unwrap(),
                &part["parent"],
                part["sold"] == true,
            )
        })
        .collect();
    let pass = json!("EXAMPLEPASS0");
    assert_eq!(
        rows,
        [
            ("EXAMPLEGAME0", &Value::Null, true),
            ("EXAMPLEPASS0", &Value::Null, true),
            ("EXAMPLESTORY", &pass, true),
            ("EXAMPLEBOWL0", &Value::Null, false),
            ("EXAMPLESKIN0", &pass, false),
        ]
    );
    assert!(
        view["pending"].as_i64().unwrap() > 0,
        "the shops are asked for the parts"
    );

    assert_eq!(view["resumes_at"], Value::Null);
    sqlx::query("UPDATE shop_state SET retry_at=?")
        .bind(t + 3600)
        .execute(&pool)
        .await
        .unwrap();
    let (_, resting) = f.call("GET", &path, Value::Null).await;
    assert_eq!(
        resting["resumes_at"],
        t + 3600,
        "every shop rests until then"
    );
    sqlx::query("UPDATE shop_state SET retry_at=0")
        .execute(&pool)
        .await
        .unwrap();

    // The hidden parts are in no list, no count and no search for a game to assign a link to.
    let (_, list) = f.call("GET", "/api/v1/wishlist", Value::Null).await;
    assert_eq!(list.as_array().unwrap().len(), 1);
    let (_, counts) = f.call("GET", "/api/v1/counts", Value::Null).await;
    assert_eq!(counts["wishlist"], 1, "{counts}");

    // Prices: an EU key and a cheaper Turkish one for the pass, the store price of the game.
    let item = |product: &'static str| {
        let (pool, id) = (pool.clone(), id.clone());
        async move {
            sqlx::query_scalar::<_, String>(
                "SELECT item_id FROM part_item WHERE wish_id=? AND product_id=?",
            )
            .bind(id)
            .bind(product)
            .fetch_one(&pool)
            .await
            .unwrap()
        }
    };
    let product = |id: &str, region: &str, allowed: Value, cents: i64| {
        json!({"id":id,"name":"Example Season Pass (DLC)","title":"Example Season Pass","platform_ids":[169],
            "addon":true,"key_game":false,"region":region,"allowed":allowed,"blocked":[],"purchase_country":"DE",
            "offers":[{"id":"q","cents":cents,"seller":null}],"availability":"in_stock"})
    };
    let parts_of = item("EXAMPLEPASS0").await;
    for (n, region, allowed, cents) in [
        (1, "Europe", json!(["DE"]), 459),
        (2, "Turkey", json!(["TR"]), 301),
    ] {
        let product = product(&format!("p{n}"), region, allowed, cents);
        sqlx::query("INSERT INTO offer_link(wish_id,source,url,latest,observed_at,review,fingerprint,auto_discovered) VALUES(?,'eneba',?,?,?,'confirmed',?,1)")
            .bind(&parts_of)
            .bind(format!("https://www.eneba.com/de/xbox-pass-{n}"))
            .bind(product.to_string())
            // Older than a price in the lists may be: the parts are only read when the owner asks.
            .bind(t - 20 * 86400)
            .bind(fingerprint(&product))
            .execute(&pool)
            .await
            .unwrap();
    }
    let (_, view) = f.call("GET", &path, Value::Null).await;
    let offers = &view["parts"][1]["offers"];
    assert_eq!(offers["key"]["cents"], 459, "{offers}");
    assert_eq!(offers["key"]["name"], "Eneba");
    assert_eq!(offers["key"]["home"], true);
    assert_eq!(offers["store"], Value::Null);
    assert_eq!(
        (&offers["world"]["cents"], &offers["world"]["home"]),
        (&json!(301), &json!(false)),
        "the cheapest region stands beside the target country"
    );

    // Set aside, kept over the next check.
    assert_eq!(
        f.call(
            "PUT",
            &format!("{path}/skipped"),
            json!({"ids":["EXAMPLEBOWL0"]})
        )
        .await
        .0,
        StatusCode::NO_CONTENT
    );
    assert_eq!(
        f.call("PUT", &format!("{path}/skipped"), json!({"ids":["x"]}))
            .await
            .0,
        StatusCode::BAD_REQUEST
    );
    f.call("POST", &path, json!({})).await;
    let view = parts_read(&f, &id).await;
    assert_eq!(view["skipped"], json!(["EXAMPLEBOWL0"]));
    assert_eq!(view["parts"][1]["offers"]["key"]["cents"], 459);

    // An outage keeps what is known; a pasted link of another product is read instead.
    f.provider.offline.store(true, Ordering::SeqCst);
    f.call("POST", &path, json!({})).await;
    let view = parts_read(&f, &id).await;
    assert_eq!(view["status"], "unavailable");
    assert_eq!(view["parts"].as_array().unwrap().len(), 5);
    f.provider.offline.store(false, Ordering::SeqCst);
    f.call(
        "POST",
        &path,
        json!({"url":"https://www.xbox.com/de-DE/games/store/example-season-pass/EXAMPLEPASS0"}),
    )
    .await;
    let view = parts_read(&f, &id).await;
    assert_eq!(view["product"]["chosen"], true);
    assert_eq!(view["parts"].as_array().unwrap().len(), 2, "{view}");
    let hidden = async || -> (i64, i64) {
        sqlx::query_as("SELECT (SELECT COUNT(*) FROM game WHERE part IS NOT NULL),(SELECT COUNT(*) FROM part_check)")
            .fetch_one(&pool)
            .await
            .unwrap()
    };
    assert_eq!(hidden().await, (2, 1), "parts of the former reading go");

    // Bought: nothing of the check is left.
    let (status, _) = f
        .call(
            "POST",
            &format!("/api/v1/wishlist/{id}/purchase"),
            json!({}),
        )
        .await;
    assert!(status.is_success(), "{status}");
    assert_eq!(hidden().await, (0, 0));
    assert_eq!(
        f.call("GET", &path, Value::Null).await.0,
        StatusCode::NOT_FOUND
    );
}

/// 1.7.0: only Xbox One and Series X|S editions can be read, and only for a target country.
#[tokio::test]
async fn parts_need_a_target_country_170() {
    let f = Fixture::new().await;
    let (_, saved) = f
        .call(
            "POST",
            "/api/v1/wishlist",
            json!({"igdb_id":2,"platform_id":169}),
        )
        .await;
    let id = saved["item"]["id"].as_str().unwrap();
    let (status, error) = f
        .call("POST", &format!("/api/v1/wishlist/{id}/parts"), json!({}))
        .await;
    assert_eq!(status, StatusCode::CONFLICT, "{error}");
    let (status, _) = f
        .call("POST", "/api/v1/wishlist/unknown/parts", json!({}))
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}
