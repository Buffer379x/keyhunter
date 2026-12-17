//! The Xbox Store as an offer source (1.5.0). Prices come from the official Microsoft catalog (`displaycatalog`, an API,
//! not a web page) for the market of the target country: list price, the regular price (MSRP) while a discount runs and
//! when the discount ends. The store of the target country is the only one read: buying in another country's store needs
//! an account in that region, not just a VPN, so the store never stands for a "Preis VPN".
//!
//! A wish finds its store products through the catalog's own search (`autosuggest`); only games or add-ons for an Xbox
//! console that can be bought get a link. The links are checked like the shops' products (title, edition, platform,
//! key type), so an exact match is confirmed automatically and everything else waits for the owner.
use super::{Availability, Product, Quote, SearchPage, ShopError};
use reqwest::{Client, redirect::Policy};
use serde_json::Value;
use std::{
    sync::LazyLock,
    time::{Duration, SystemTime, UNIX_EPOCH},
};
use tokio::{
    sync::Mutex,
    time::{Instant, sleep_until},
};
use url::Url;

/// Host of the store links (the page the owner opens); the prices are read from [`CATALOG`].
pub(super) const HOST: &str = "www.xbox.com";
const CATALOG: &str = "https://displaycatalog.mp.microsoft.com/v7.0/products";
const SUGGEST: &str = "https://displaycatalog.mp.microsoft.com/v7.0/productFamilies/autosuggest";
/// English titles: the catalog index (IGDB) names games in English, so the titles match without translation.
const LANGUAGE: &str = "en-us";
/// Largest catalog answer read; one product is about 50 KiB, ten are well below this.
const MAX_BODY: usize = 4 * 1024 * 1024;
/// Most store products one search links to a wish.
const MAX_SEARCH: usize = 10;
/// Pause between two catalog requests: one at a time, never faster than this.
const SPACING: Duration = Duration::from_secs(1);
/// Only euro prices count: KeyHunter compares in euro (`app_settings.currency`).
const CURRENCY: &str = "EUR";

static CLIENT: LazyLock<Option<Client>> = LazyLock::new(|| {
    Client::builder()
        .https_only(true)
        .redirect(Policy::none())
        .user_agent("Keyhunter")
        .connect_timeout(Duration::from_secs(5))
        .timeout(Duration::from_secs(15))
        .build()
        .ok()
});
static NEXT: LazyLock<Mutex<Instant>> = LazyLock::new(|| Mutex::new(Instant::now()));

/// A store id: 12 letters and digits ("9NKX70BBCDRN").
fn valid_id(id: &str) -> bool {
    id.len() == 12 && id.bytes().all(|b| b.is_ascii_alphanumeric())
}

/// The canonical store link of a store id; xbox.com forwards it to the visitor's language.
pub(super) fn link(id: &str) -> String {
    format!("https://{HOST}/games/store/-/{}", id.to_ascii_uppercase())
}

/// A store page link of xbox.com (any language and slug, "https://www.xbox.com/de-DE/games/store/forza-horizon-5/9NKX70BBCDRN")
/// as its canonical link; anything else is no store link.
pub(super) fn product_url(raw: &str) -> Option<Url> {
    let url = Url::parse(raw).ok()?;
    if url.scheme() != "https"
        || url.host_str() != Some(HOST)
        || url.port().is_some()
        || !url.username().is_empty()
        || url.password().is_some()
        || url.query().is_some()
        || url.fragment().is_some()
    {
        return None;
    }
    let segments: Vec<&str> = url.path().trim_end_matches('/').split('/').collect();
    let store = segments.windows(2).position(|w| w == ["games", "store"])?;
    let id = *segments.last()?;
    (segments.len() >= store + 4 && valid_id(id)).then(|| Url::parse(&link(id)).ok())?
}

/// The store id of a canonical link from [`product_url`].
fn id_of(url: &Url) -> Option<String> {
    url.path()
        .rsplit('/')
        .next()
        .filter(|id| valid_id(id))
        .map(str::to_ascii_uppercase)
}

async fn get_json(url: Url) -> Result<Value, ShopError> {
    let client = CLIENT.as_ref().ok_or(ShopError::Network)?;
    let mut next = NEXT.lock().await;
    sleep_until(*next).await;
    let result = async {
        let response = client
            .get(url)
            .header(reqwest::header::ACCEPT, "application/json")
            .send()
            .await
            .map_err(|_| ShopError::Network)?;
        match response.status().as_u16() {
            200 => {}
            404 => return Err(ShopError::NotFound),
            429 | 503 => {
                let wait = response
                    .headers()
                    .get(reqwest::header::RETRY_AFTER)
                    .and_then(|v| v.to_str().ok())
                    .and_then(|v| v.parse::<i64>().ok())
                    .unwrap_or(900);
                return Err(ShopError::Throttled(wait.clamp(60, 86400)));
            }
            401 | 403 => return Err(ShopError::Denied),
            _ => return Err(ShopError::Network),
        }
        if response
            .content_length()
            .is_some_and(|size| size > MAX_BODY as u64)
        {
            return Err(ShopError::Parse);
        }
        let mut response = response;
        let mut bytes = Vec::new();
        while let Some(chunk) = response.chunk().await.map_err(|_| ShopError::Network)? {
            if bytes.len() + chunk.len() > MAX_BODY {
                return Err(ShopError::Parse);
            }
            bytes.extend_from_slice(&chunk);
        }
        serde_json::from_slice(&bytes).map_err(|_| ShopError::Parse)
    }
    .await;
    *next = Instant::now() + SPACING;
    result
}

/// A two-letter market, upper case; anything else reads nothing.
fn market_of(country: &str) -> Option<String> {
    (country.len() == 2 && country.bytes().all(|b| b.is_ascii_alphabetic()))
        .then(|| country.to_ascii_uppercase())
}

fn catalog_url(ids: &[String], market: &str) -> Url {
    let mut url = Url::parse(CATALOG).expect("static url");
    url.query_pairs_mut()
        .append_pair("bigIds", &ids.join(","))
        .append_pair("market", market)
        .append_pair("languages", LANGUAGE);
    url
}

/// The store product behind a canonical link, priced for `country` (the target country).
pub(super) async fn product(url: &Url, country: &str) -> Result<Product, ShopError> {
    let id = id_of(url).ok_or(ShopError::Denied)?;
    let Some(market) = market_of(country) else {
        // Without a target country there is no store to read; the link waits without a price.
        return Err(ShopError::NotFound);
    };
    let data = get_json(catalog_url(std::slice::from_ref(&id), &market)).await?;
    let found = data["Products"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|p| {
            p["ProductId"]
                .as_str()
                .is_some_and(|p| p.eq_ignore_ascii_case(&id))
        })
        .ok_or(ShopError::NotFound)?;
    parse(found, &market, unix_now())
}

fn unix_now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_secs()).unwrap_or(i64::MAX))
}

/// Seconds of an ISO time of the catalog ("2027-01-07T09:59:59.0000000Z", UTC); `None` for the "open end" years 9998
/// and 9999 and for anything that is no such time.
fn time_of(value: &Value) -> Option<i64> {
    let raw = value.as_str()?.as_bytes();
    if raw.len() < 19
        || raw[4] != b'-'
        || raw[7] != b'-'
        || raw[10] != b'T'
        || raw[13] != b':'
        || raw[16] != b':'
    {
        return None;
    }
    let number = |from: usize, to: usize| -> Option<i64> {
        std::str::from_utf8(&raw[from..to]).ok()?.parse().ok()
    };
    let (year, month, day) = (number(0, 4)?, number(5, 7)?, number(8, 10)?);
    let (hour, minute, second) = (number(11, 13)?, number(14, 16)?, number(17, 19)?);
    if year >= 9000
        || !(1..=12).contains(&month)
        || !(1..=31).contains(&day)
        || hour > 23
        || minute > 59
        || second > 60
    {
        return None;
    }
    // Days since 1970-01-01 from a civil date (Howard Hinnant's algorithm, the inverse of `wishlist::civil`).
    let y = if month <= 2 { year - 1 } else { year };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let doy = (153 * (month + if month > 2 { -3 } else { 9 }) + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146_097 + doe - 719_468;
    Some(days * 86_400 + hour * 3600 + minute * 60 + second)
}

fn cents(value: &Value) -> Option<i64> {
    let amount = value.as_f64()?;
    let cents = (amount * 100.0).round();
    (1.0..=10_000_000.0)
        .contains(&cents)
        .then_some(cents as i64)
}

/// The console generations of a product as IGDB platforms (Xbox Series X|S 169, Xbox One 49).
fn platforms(product: &Value) -> Vec<i64> {
    let mut ids: Vec<i64> = product["Properties"]["XboxConsoleGenCompatible"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|generation| match generation.as_str()? {
            "ConsoleGen9" => Some(169),
            "ConsoleGen8" => Some(49),
            _ => None,
        })
        .collect();
    ids.sort_unstable();
    ids.dedup();
    ids
}

/// An offer of the store: a purchase for an Xbox console, without a membership condition, in force now.
struct Offer {
    sku: String,
    cents: i64,
    msrp: Option<i64>,
    end: Option<i64>,
    currency: String,
}

fn offers(product: &Value, now: i64) -> Vec<Offer> {
    let mut found = vec![];
    for sku in product["DisplaySkuAvailabilities"]
        .as_array()
        .into_iter()
        .flatten()
    {
        if sku["Sku"]["Properties"]["IsTrial"].as_bool() == Some(true) {
            continue;
        }
        let sku_id = sku["Sku"]["SkuId"].as_str().unwrap_or_default().to_string();
        for availability in sku["Availabilities"].as_array().into_iter().flatten() {
            let purchase = availability["Actions"]
                .as_array()
                .is_some_and(|actions| actions.iter().any(|a| a == "Purchase"));
            let console = availability["Conditions"]["ClientConditions"]["AllowedPlatforms"]
                .as_array()
                .is_none_or(|all| all.iter().any(|p| p["PlatformName"] == "Windows.Xbox"));
            let conditions = &availability["Conditions"];
            let started = time_of(&conditions["StartDate"]).is_none_or(|start| start <= now);
            let running = time_of(&conditions["EndDate"]).is_none_or(|end| end > now);
            if !purchase
                || !console
                || availability["RemediationRequired"].as_bool() == Some(true)
                || !started
                || !running
            {
                continue;
            }
            let price = &availability["OrderManagementData"]["Price"];
            let Some(list) = cents(&price["ListPrice"]) else {
                continue;
            };
            found.push(Offer {
                sku: sku_id.clone(),
                cents: list,
                msrp: cents(&price["MSRP"]),
                end: time_of(&conditions["EndDate"]),
                currency: price["CurrencyCode"]
                    .as_str()
                    .unwrap_or_default()
                    .to_string(),
            });
        }
        // The first full SKU is the product itself; further SKUs are other configurations.
        if !found.is_empty() {
            break;
        }
    }
    found
}

/// A catalog product as a [`Product`] of the market: one quote, the lowest purchase price in euro, with the regular
/// price and the end of a running discount.
fn parse(product: &Value, market: &str, now: i64) -> Result<Product, ShopError> {
    let id = product["ProductId"]
        .as_str()
        .filter(|id| valid_id(id))
        .ok_or(ShopError::Parse)?
        .to_ascii_uppercase();
    let title = product["LocalizedProperties"]
        .as_array()
        .and_then(|all| all.first())
        .and_then(|p| p["ProductTitle"].as_str())
        .map(str::trim)
        .filter(|t| !t.is_empty() && t.chars().count() <= 300)
        .ok_or(ShopError::Parse)?
        .to_string();
    let kind = product["ProductType"].as_str().unwrap_or_default();
    let platform_ids = platforms(product);
    let all = offers(product, now);
    let euro: Vec<&Offer> = all.iter().filter(|o| o.currency == CURRENCY).collect();
    let best = euro.iter().min_by_key(|o| o.cents);
    let offers = best
        .map(|best| {
            let regular = euro
                .iter()
                .filter_map(|o| o.msrp)
                .max()
                .filter(|m| *m > best.cents);
            vec![Quote {
                id: best.sku.clone(),
                cents: best.cents,
                seller: Some("Microsoft".into()),
                list_cents: regular,
                until: regular.and(best.end),
            }]
        })
        .unwrap_or_default();
    let availability = if !offers.is_empty() {
        Availability::InStock
    } else if all.is_empty() {
        // Not for sale in this market (only in a bundle, only with Game Pass, not released).
        Availability::SoldOut
    } else {
        // For sale, but not in euro: KeyHunter cannot compare it.
        Availability::Unknown
    };
    Ok(Product {
        id,
        name: title.clone(),
        title,
        platform_ids,
        platform_unknown: false,
        key_game: kind == "Game",
        addon: kind == "Durable",
        region: Some(market.to_string()),
        allowed: vec![market.to_string()],
        blocked: vec![],
        purchase_country: Some(market.to_string()),
        activation_from_title: false,
        offers,
        availability,
    })
}

/// The store products for the title keys of a wish: the catalog search for the first key, games and add-ons whose title
/// starts with it, then only those that can be bought for an Xbox console in the market. One page, no continuation.
pub(super) async fn search_page(keys: &[String], country: &str) -> Result<SearchPage, ShopError> {
    let empty = SearchPage {
        urls: vec![],
        next_page: None,
    };
    let (Some(key), Some(market)) = (keys.first().filter(|k| !k.is_empty()), market_of(country))
    else {
        return Ok(empty);
    };
    let mut url = Url::parse(SUGGEST).expect("static url");
    url.query_pairs_mut()
        .append_pair("market", &market)
        .append_pair("languages", LANGUAGE)
        .append_pair("query", &key.chars().take(120).collect::<String>())
        .append_pair("productFamilyNames", "Games")
        .append_pair("platformdependencyname", "windows.xbox");
    let ids = suggested(&get_json(url).await?, keys);
    if ids.is_empty() {
        return Ok(empty);
    }
    let data = get_json(catalog_url(&ids, &market)).await?;
    let now = unix_now();
    let urls = data["Products"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|p| parse(p, &market, now).ok())
        .filter(|p| {
            (p.key_game || p.addon)
                && !p.platform_ids.is_empty()
                && p.availability != Availability::SoldOut
        })
        .map(|p| link(&p.id))
        .collect();
    Ok(SearchPage {
        urls,
        next_page: None,
    })
}

/// Store ids of the search answer whose title starts with one of the keys (as whole words), games and add-ons only.
fn suggested(data: &Value, keys: &[String]) -> Vec<String> {
    let mut ids: Vec<String> = vec![];
    for product in data["Results"]
        .as_array()
        .into_iter()
        .flatten()
        .flat_map(|r| r["Products"].as_array().into_iter().flatten())
    {
        let (Some(id), Some(title)) = (product["ProductId"].as_str(), product["Title"].as_str())
        else {
            continue;
        };
        let title = super::title_key(title);
        let fits = keys
            .iter()
            .any(|key| title == *key || title.starts_with(&format!("{key} ")));
        if valid_id(id)
            && matches!(product["Type"].as_str(), Some("Game" | "Durable"))
            && fits
            && !ids.iter().any(|known| known.eq_ignore_ascii_case(id))
        {
            ids.push(id.to_ascii_uppercase());
        }
        if ids.len() == MAX_SEARCH {
            break;
        }
    }
    ids
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// A catalog product as the API returns it (fields cut to what KeyHunter reads), with a discount until 7 Jan 2027.
    fn catalog(kind: &str) -> Value {
        json!({
            "ProductId": "9NKX70BBCDRN",
            "ProductType": kind,
            "LocalizedProperties": [{"ProductTitle": "Forza Horizon 5 Standard Edition"}],
            "Properties": {"XboxConsoleGenCompatible": ["ConsoleGen8", "ConsoleGen9"]},
            "DisplaySkuAvailabilities": [{
                "Sku": {"SkuId": "0010", "Properties": {"IsTrial": false}},
                "Availabilities": [
                    {"Actions": ["Details", "Purchase", "Browse"], "Conditions": {"StartDate": "2026-12-10T10:00:00.0000000Z", "EndDate": "2027-01-07T09:59:59.0000000Z",
                        "ClientConditions": {"AllowedPlatforms": [{"PlatformName": "Windows.Desktop"}, {"PlatformName": "Windows.Xbox"}]}},
                     "OrderManagementData": {"Price": {"CurrencyCode": "EUR", "ListPrice": 27.99, "MSRP": 69.99}}},
                    {"Actions": ["Details", "Purchase"], "RemediationRequired": true, "Conditions": {"EndDate": "2027-01-07T09:59:59.0000000Z"},
                     "OrderManagementData": {"Price": {"CurrencyCode": "EUR", "ListPrice": 0.0, "MSRP": 0.0}}},
                    {"Actions": ["Details", "Purchase"], "Conditions": {"EndDate": "2026-12-01T00:00:00.0000000Z"},
                     "OrderManagementData": {"Price": {"CurrencyCode": "EUR", "ListPrice": 9.99, "MSRP": 69.99}}},
                    {"Actions": ["License", "Browse", "Details"], "Conditions": {"EndDate": "9998-12-30T00:00:00.0000000Z"},
                     "OrderManagementData": {"Price": {"CurrencyCode": "USD", "ListPrice": 0.0, "MSRP": 0.0}}}
                ]
            }]
        })
    }
    const NOW: i64 = 1_797_000_000; // 13 Dec 2026

    #[test]
    fn a_running_discount_keeps_the_regular_price_and_its_end() {
        let product = parse(&catalog("Game"), "DE", NOW).unwrap();
        assert_eq!(product.title, "Forza Horizon 5 Standard Edition");
        assert_eq!(product.platform_ids, [49, 169]);
        assert!(product.key_game && !product.addon);
        assert_eq!(product.region.as_deref(), Some("DE"));
        assert_eq!(product.activation("DE"), "confirmed");
        assert_eq!(product.activation("AT"), "unknown");
        assert_eq!(product.availability, Availability::InStock);
        let quote = &product.offers[0];
        // The membership price (remediation) and the ended sale do not count.
        assert_eq!((quote.cents, quote.list_cents), (2799, Some(6999)));
        assert_eq!(quote.until, Some(1_799_315_999));
    }

    #[test]
    fn the_regular_price_has_no_discount_and_other_currencies_do_not_count() {
        let mut regular = catalog("Durable");
        regular["DisplaySkuAvailabilities"][0]["Availabilities"][0]["OrderManagementData"]["Price"]
            ["ListPrice"] = json!(69.99);
        regular["DisplaySkuAvailabilities"][0]["Availabilities"][0]["Conditions"]["EndDate"] =
            json!("9998-12-30T00:00:00.0000000Z");
        let product = parse(&regular, "DE", NOW).unwrap();
        assert!(product.addon && !product.key_game);
        let quote = &product.offers[0];
        assert_eq!(
            (quote.cents, quote.list_cents, quote.until),
            (6999, None, None)
        );

        let mut pounds = catalog("Game");
        pounds["DisplaySkuAvailabilities"][0]["Availabilities"][0]["OrderManagementData"]["Price"]
            ["CurrencyCode"] = json!("GBP");
        let product = parse(&pounds, "GB", NOW).unwrap();
        assert!(product.offers.is_empty());
        assert_eq!(product.availability, Availability::Unknown);

        // Only in a bundle or with Game Pass: nothing to buy, no price.
        let mut redeem = catalog("Game");
        redeem["DisplaySkuAvailabilities"][0]["Availabilities"] = json!([{"Actions": ["Details", "Redeem"],
            "OrderManagementData": {"Price": {"CurrencyCode": "EUR", "ListPrice": 0.0, "MSRP": 0.0}}}]);
        let product = parse(&redeem, "DE", NOW).unwrap();
        assert_eq!(product.availability, Availability::SoldOut);
        assert!(product.offers.is_empty());
    }

    #[test]
    fn pc_only_offers_and_trials_do_not_count() {
        let mut pc = catalog("Game");
        pc["DisplaySkuAvailabilities"][0]["Availabilities"][0]["Conditions"]["ClientConditions"]
            ["AllowedPlatforms"] = json!([{"PlatformName": "Windows.Desktop"}]);
        assert!(parse(&pc, "DE", NOW).unwrap().offers.is_empty());
        let mut trial = catalog("Game");
        trial["DisplaySkuAvailabilities"][0]["Sku"]["Properties"]["IsTrial"] = json!(true);
        assert!(parse(&trial, "DE", NOW).unwrap().offers.is_empty());
        let mut pc_game = catalog("Game");
        pc_game["Properties"] = json!({});
        assert!(parse(&pc_game, "DE", NOW).unwrap().platform_ids.is_empty());
    }

    #[test]
    fn catalog_times_are_utc_seconds() {
        assert_eq!(
            time_of(&json!("2027-01-07T09:59:59.0000000Z")),
            Some(1_799_315_999)
        );
        assert_eq!(time_of(&json!("1970-01-01T00:00:00Z")), Some(0));
        assert_eq!(time_of(&json!("2024-02-29T12:00:00Z")), Some(1_709_208_000));
        assert_eq!(time_of(&json!("9998-12-30T00:00:00.0000000Z")), None);
        assert_eq!(time_of(&json!("soon")), None);
    }

    #[test]
    fn store_links_are_canonical_and_only_xbox_com() {
        for raw in [
            "https://www.xbox.com/de-DE/games/store/forza-horizon-5-standard-edition/9NKX70BBCDRN",
            "https://www.xbox.com/en-US/games/store/-/9nkx70bbcdrn/",
            "https://www.xbox.com/games/store/-/9NKX70BBCDRN",
        ] {
            assert_eq!(
                product_url(raw).unwrap().as_str(),
                "https://www.xbox.com/games/store/-/9NKX70BBCDRN",
                "{raw}"
            );
        }
        for raw in [
            "http://www.xbox.com/games/store/-/9NKX70BBCDRN",
            "https://www.xbox.com.example.com/games/store/-/9NKX70BBCDRN",
            "https://www.xbox.com/games/store/-/9NKX70BBCDRN?x=1",
            "https://www.xbox.com/de-DE/games/forza-horizon-5",
            "https://www.xbox.com/games/store/-/TOOSHORT",
            "https://www.microsoft.com/store/productId/9NKX70BBCDRN",
        ] {
            assert!(product_url(raw).is_none(), "{raw}");
        }
    }

    #[test]
    fn the_search_keeps_games_and_add_ons_that_start_with_the_title() {
        let answer = json!({"Results": [{"ProductFamilyName": "Games", "Products": [
            {"ProductId": "9MTLKM2DJMZ2", "Title": "Forza Horizon 5 Premium Edition", "Type": "Game"},
            {"ProductId": "9NKX70BBCDRN", "Title": "Forza Horizon 5 Standard Edition", "Type": "Game"},
            {"ProductId": "9PCR7TSM1S96", "Title": "Forza Horizon 5 Rally Adventure", "Type": "Durable"},
            {"ProductId": "9P4P5VWJWD6S", "Title": "Treasure Map for Forza Horizon 5", "Type": "Durable"},
            {"ProductId": "9P7V09FQ5C56", "Title": "Forza Horizon 4 + 5 Premium Upgrade Bundle", "Type": "Game"},
            {"ProductId": "9WZDNCRFJ3Q2", "Title": "Forza Horizon 5 Soundtrack", "Type": "Application"},
            {"ProductId": "9NKX70BBCDRN", "Title": "Forza Horizon 5 Standard Edition", "Type": "Game"},
            {"ProductId": "9ABC", "Title": "Forza Horizon 5", "Type": "Game"}
        ]}]});
        assert_eq!(
            suggested(&answer, &["forza horizon 5".into()]),
            ["9MTLKM2DJMZ2", "9NKX70BBCDRN", "9PCR7TSM1S96"]
        );
        assert!(suggested(&answer, &["forza horizon 50".into()]).is_empty());
    }
}
