//! The Xbox Store as an offer source (1.5.0). Prices come from the official Microsoft catalog (`displaycatalog`, an API,
//! not a web page) for the market of the target country: list price, the regular price (MSRP) while a discount runs and
//! when the discount ends. The store of the target country is the only one read: buying in another country's store needs
//! an account in that region, not just a VPN, so the store never stands for a "Preis VPN".
//!
//! A wish finds its store products through the catalog's own search (`autosuggest`); only games or add-ons for an Xbox
//! console that can be bought get a link. The links are checked like the shops' products (title, edition, platform,
//! key type), so an exact match is confirmed automatically and everything else waits for the owner.
use super::{
    Availability, Product, Quote, SearchPage, ShopError, match_key, match_words, near_names,
    titles::{other_numbers, spans},
    written_alike,
};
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
/// Most products one catalog request asks for (about 50 KiB each, see [`MAX_BODY`]).
const MAX_RAW: usize = 15;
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
pub(crate) fn link(id: &str) -> String {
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
                    .and_then(|v| {
                        v.parse::<i64>().ok().or_else(|| {
                            httpdate::parse_http_date(v).ok().map(|date| {
                                date.duration_since(SystemTime::now())
                                    .unwrap_or_default()
                                    .as_secs() as i64
                            })
                        })
                    })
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

fn catalog_url(ids: &[String], market: &str, language: &str) -> Url {
    let mut url = Url::parse(CATALOG).expect("static url");
    url.query_pairs_mut()
        .append_pair("bigIds", &ids.join(","))
        .append_pair("market", market)
        .append_pair("languages", language);
    url
}

/// The raw catalog products with these store ids, their texts in `language` (1.7.0, `parts`); unknown ids are left out.
pub(crate) async fn raw_products(
    ids: &[String],
    market: &str,
    language: &str,
) -> Result<Vec<Value>, ShopError> {
    let market = market_of(market).ok_or(ShopError::NotFound)?;
    let ids: Vec<String> = ids.iter().filter(|id| valid_id(id)).cloned().collect();
    let mut all = vec![];
    for chunk in ids.chunks(MAX_RAW) {
        let mut data = get_json(catalog_url(chunk, &market, language)).await?;
        if let Some(products) = data["Products"].as_array_mut() {
            all.append(products);
        }
    }
    Ok(all)
}

/// Id, title and type of the products the store's search answers to a text (1.7.0, `parts`).
pub(crate) async fn titles(
    text: &str,
    market: &str,
) -> Result<Vec<(String, String, String)>, ShopError> {
    let market = market_of(market).ok_or(ShopError::NotFound)?;
    let data = answer(text, &market).await?;
    Ok(answered(&data)
        .map(|(id, title, kind)| (id.to_ascii_uppercase(), title.into(), kind.into()))
        .collect())
}

/// Whether the store sells the catalog product by itself for euro on an Xbox console now.
pub(crate) fn sold(product: &Value) -> bool {
    offers(product, unix_now())
        .iter()
        .any(|offer| offer.currency == CURRENCY)
}

/// The store product behind a canonical link, priced for `country` (the target country).
pub(super) async fn product(url: &Url, country: &str) -> Result<Product, ShopError> {
    let id = id_of(url).ok_or(ShopError::Denied)?;
    let Some(market) = market_of(country) else {
        // Without a target country there is no store to read; the link waits without a price.
        return Err(ShopError::NotFound);
    };
    let data = get_json(catalog_url(std::slice::from_ref(&id), &market, LANGUAGE)).await?;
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
/// and 9999 and for anything that is no such time (only UTC, written with "Z", an optional fraction before it).
pub(crate) fn time_of(value: &Value) -> Option<i64> {
    let raw = value.as_str()?.as_bytes();
    if raw.len() < 20
        || raw[4] != b'-'
        || raw[7] != b'-'
        || raw[10] != b'T'
        || raw[13] != b':'
        || raw[16] != b':'
        || raw.last() != Some(&b'Z')
    {
        return None;
    }
    let rest = &raw[19..raw.len() - 1];
    if !(rest.is_empty()
        || rest[0] == b'.' && rest.len() > 1 && rest[1..].iter().all(u8::is_ascii_digit))
    {
        return None;
    }
    let number = |from: usize, to: usize| -> Option<i64> {
        let digits = &raw[from..to];
        if !digits.iter().all(u8::is_ascii_digit) {
            return None;
        }
        std::str::from_utf8(digits).ok()?.parse().ok()
    };
    let (year, month, day) = (number(0, 4)?, number(5, 7)?, number(8, 10)?);
    let (hour, minute, second) = (number(11, 13)?, number(14, 16)?, number(17, 19)?);
    let leap = year % 4 == 0 && (year % 100 != 0 || year % 400 == 0);
    let days_in_month = match month {
        2 if leap => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    };
    if year >= 9000
        || !(1..=12).contains(&month)
        || !(1..=days_in_month).contains(&day)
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
pub(crate) fn platforms(product: &Value) -> Vec<i64> {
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

/// The end of an offer's window: `Ok(None)` without one (missing, null or the catalog's open end in 9998/9999),
/// `Err(())` for a value that is no time, so a malformed restriction never counts as unrestricted.
fn window(value: &Value) -> Result<Option<i64>, ()> {
    match value {
        Value::Null => Ok(None),
        Value::String(text) if open_end(text) => Ok(None),
        _ => time_of(value).map(Some).ok_or(()),
    }
}

/// The catalog's "no end": a well-formed time in the year 9998 or 9999.
fn open_end(text: &str) -> bool {
    (text.starts_with("9998-") || text.starts_with("9999-"))
        && time_of(&Value::String(format!("2000{}", &text[4..]))).is_some()
}

/// An SKU id longer than this is no catalog id; it is never copied (bounded work on odd answers).
const MAX_SKU_ID: usize = 64;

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
    // Every full SKU counts (the cheapest euro offer wins in `parse`); trials and odd ids never.
    for sku in product["DisplaySkuAvailabilities"]
        .as_array()
        .into_iter()
        .flatten()
    {
        let trial = &sku["Sku"]["Properties"]["IsTrial"];
        if !(trial.is_null() || trial.as_bool() == Some(false)) {
            continue;
        }
        let Some(sku_id) = sku["Sku"]["SkuId"]
            .as_str()
            .filter(|id| !id.is_empty() && id.len() <= MAX_SKU_ID)
        else {
            continue;
        };
        for availability in sku["Availabilities"].as_array().into_iter().flatten() {
            let purchase = availability["Actions"]
                .as_array()
                .is_some_and(|actions| actions.iter().any(|a| a == "Purchase"));
            let platforms = &availability["Conditions"]["ClientConditions"]["AllowedPlatforms"];
            // No list: the offer holds on every platform; a list must name the console; anything else is malformed.
            let console = platforms.is_null()
                || platforms
                    .as_array()
                    .is_some_and(|all| all.iter().any(|p| p["PlatformName"] == "Windows.Xbox"));
            let conditions = &availability["Conditions"];
            let (Ok(start), Ok(end)) = (
                window(&conditions["StartDate"]),
                window(&conditions["EndDate"]),
            ) else {
                continue;
            };
            // A start in the "no end" years means the offer never starts.
            if conditions["StartDate"].as_str().is_some_and(open_end) {
                continue;
            }
            let remediation = &availability["RemediationRequired"];
            if !purchase
                || !console
                || !(remediation.is_null() || remediation.as_bool() == Some(false))
                || start.is_some_and(|start| start > now)
                || end.is_some_and(|end| end <= now)
            {
                continue;
            }
            let price = &availability["OrderManagementData"]["Price"];
            let Some(list) = cents(&price["ListPrice"]) else {
                continue;
            };
            let Some(currency) = price["CurrencyCode"]
                .as_str()
                .filter(|code| code.len() == 3)
            else {
                continue;
            };
            // Keep only the cheapest offer per currency, so an answer with thousands of offers stays small.
            let offer = Offer {
                sku: sku_id.to_string(),
                cents: list,
                msrp: cents(&price["MSRP"]),
                end,
                currency: currency.to_string(),
            };
            match found
                .iter()
                .position(|o: &Offer| o.currency == offer.currency)
            {
                Some(at) if found[at].cents <= offer.cents => {}
                Some(at) => found[at] = offer,
                // A euro offer always finds room; other currencies only count as "for sale, not in euro".
                None if found.len() < 8 || offer.currency == CURRENCY => found.push(offer),
                None => {}
            }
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
            let regular = best.msrp.filter(|m| *m > best.cents);
            vec![Quote {
                id: best.sku.clone(),
                cents: best.cents,
                seller: Some("Microsoft".into()),
                list_cents: regular,
                // The end of the offer's window, a discount or not: after it the price is gone.
                until: best.end,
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

/// Most requests one search sends ([`Texts`]).
const MAX_TEXTS: usize = 8;

/// The texts one search asks the store for, in turn, until one finds the wish (1.6.2). The store's search only finds titles
/// that begin with the text sign for sign: "Dragons Dogma 2" finds nothing, "Dragon's Dogma 2" does, "Street Fighter 6"
/// does not, because the title is "Street Fighter™ 6". So the catalog name comes first, then with its numbers written the
/// other way, then its first words; the titles found by those show how the store writes the beginning, and the next text
/// goes one word further from there ("Call of Duty" → "Call of Duty®: Modern" → "Call of Duty®: Modern Warfare® III").
pub(crate) struct Texts {
    /// The words of the name and the number of them the store's spelling is known for.
    name: String,
    words: Vec<(String, usize)>,
    known: usize,
    waiting: std::collections::VecDeque<String>,
    asked: Vec<String>,
}

impl Texts {
    pub(crate) fn new(name: &str) -> Self {
        let name: String = name.trim().chars().take(120).collect();
        let words = spans(&name);
        let mut waiting = std::collections::VecDeque::from([name.clone()]);
        waiting.extend(other_numbers(&name));
        for count in [2, 1] {
            if words.len() > count {
                waiting.push_back(name[..words[count - 1].1].to_owned());
            }
        }
        Self {
            name,
            words,
            known: 0,
            waiting,
            asked: vec![],
        }
    }

    pub(crate) fn next(&mut self) -> Option<String> {
        if self.asked.len() >= MAX_TEXTS {
            return None;
        }
        loop {
            let text = self.waiting.pop_front()?;
            // One or two letters find anything.
            if text.chars().count() >= 3 && !self.asked.contains(&text) {
                self.asked.push(text.clone());
                return Some(text);
            }
        }
    }

    /// Reads the store's spelling of the longest common beginning from titles that are not the wish.
    pub(crate) fn learn<'a>(&mut self, titles: impl Iterator<Item = &'a str>) {
        let before = self.known;
        // The beginnings with the signs up to the next word, "Call of Duty®: " and "Call of Duty® ".
        let mut beginnings: Vec<String> = vec![];
        for title in titles {
            let found = spans(title);
            let common = found
                .iter()
                .zip(&self.words)
                .take_while(|((a, _), (b, _))| a == b)
                .count();
            if common <= before || common < self.known || common >= self.words.len() {
                continue;
            }
            if common > self.known {
                self.known = common;
                beginnings.clear();
            }
            let end = found[common - 1].1;
            let beginning = match title[end..].find(char::is_alphanumeric) {
                Some(gap) => title[..end + gap].to_owned(),
                None => format!("{} ", title.trim_end()),
            };
            if !beginnings.contains(&beginning) {
                beginnings.push(beginning);
            }
        }
        if beginnings.is_empty() {
            return;
        }
        let from = self.words[self.known - 1].1;
        let word = self.name[from..self.words[self.known].1]
            .trim_start_matches(|c: char| !c.is_alphanumeric());
        let mut texts = vec![];
        for word in [Some(word.to_owned()), other_numbers(word)]
            .into_iter()
            .flatten()
        {
            // Two ways to write the beginning are enough, the ones with a further word first.
            beginnings
                .sort_by_key(|beginning| beginning.ends_with("® ") || beginning.ends_with("™ "));
            texts.extend(beginnings.iter().take(2).map(|b| format!("{b}{word}")));
        }
        for text in texts.into_iter().rev() {
            self.waiting.push_front(text);
        }
    }
}

/// The products of a search answer: store id, title and type.
fn answered(data: &Value) -> impl Iterator<Item = (&str, &str, &str)> {
    data["Results"]
        .as_array()
        .into_iter()
        .flatten()
        .flat_map(|r| r["Products"].as_array().into_iter().flatten())
        .filter_map(|p| {
            Some((
                p["ProductId"].as_str()?,
                p["Title"].as_str()?,
                p["Type"].as_str()?,
            ))
        })
}

/// The store products for the names of a wish: the catalog search for the first name ([`Texts`]), games and add-ons whose
/// title starts with one of them, then only those that can be bought for an Xbox console in the market. One page, no
/// continuation.
pub(super) async fn search_page(names: &[String], country: &str) -> Result<SearchPage, ShopError> {
    let empty = SearchPage {
        urls: vec![],
        next_page: None,
    };
    let (Some(name), Some(market)) = (names.first(), market_of(country)) else {
        return Ok(empty);
    };
    let keys: Vec<String> = near_names(name)
        .iter()
        .map(|name| match_key(name))
        .collect();
    let (mut near, own): (Vec<String>, Vec<String>) = names
        .iter()
        .cloned()
        .partition(|name| keys.contains(&match_key(name)));
    // The store itself never mixes up "Modern Warfare 3" and "Modern Warfare III".
    let plain = match_words(name).join(" ");
    near.retain(|name| written_alike(name, &plain));
    let mut texts = Texts::new(name);
    let (mut ids, mut near_ids) = (vec![], vec![]);
    let mut title = None;
    while let Some(text) = texts.next() {
        let data = answer(&text, &market).await?;
        near_ids.extend(named(&data, &near));
        ids = suggested(&data, &own);
        if let Some(id) = ids.first() {
            title = answered(&data)
                .find(|(found, _, _)| found.eq_ignore_ascii_case(id))
                .map(|(_, title, _)| title.to_owned());
            break;
        }
        texts.learn(answered(&data).map(|(_, title, _)| title));
    }
    let mut urls = buyable(&ids, &market).await?;
    if urls.is_empty() {
        // A game the store no longer sells by itself may be there as its "Cross-Gen Edition" (1.6.2).
        if let (true, Some(title)) = (near_ids.is_empty(), title) {
            near_ids = named(&answer(&title, &market).await?, &near);
        }
        near_ids.sort();
        near_ids.dedup();
        near_ids.truncate(MAX_SEARCH);
        urls = buyable(&near_ids, &market).await?;
    }
    Ok(SearchPage {
        urls,
        next_page: None,
    })
}

/// The store's answer to a search text.
async fn answer(text: &str, market: &str) -> Result<Value, ShopError> {
    let mut url = Url::parse(SUGGEST).expect("static url");
    url.query_pairs_mut()
        .append_pair("market", market)
        .append_pair("languages", LANGUAGE)
        .append_pair("query", text)
        .append_pair("productFamilyNames", "Games")
        .append_pair("platformdependencyname", "windows.xbox");
    get_json(url).await
}

/// The links of the products that can be bought for an Xbox console in the market.
async fn buyable(ids: &[String], market: &str) -> Result<Vec<String>, ShopError> {
    if ids.is_empty() {
        return Ok(vec![]);
    }
    let data = get_json(catalog_url(ids, market, LANGUAGE)).await?;
    let now = unix_now();
    Ok(data["Products"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|p| parse(p, market, now).ok())
        .filter(|p| {
            (p.key_game || p.addon)
                && !p.platform_ids.is_empty()
                && p.availability != Availability::SoldOut
        })
        .map(|p| link(&p.id))
        .collect())
}

/// Store ids of the games and add-ons in the search answer with exactly one of the names; with several, only those that
/// also write its numbers alike.
fn named(data: &Value, names: &[String]) -> Vec<String> {
    let keys: Vec<(String, &String)> = names.iter().map(|name| (match_key(name), name)).collect();
    let mut found: Vec<(String, bool)> = vec![];
    for (id, title, kind) in answered(data) {
        let id = id.to_ascii_uppercase();
        if !valid_id(&id) || !matches!(kind, "Game" | "Durable") {
            continue;
        }
        let key = match_key(title);
        let mut same = keys.iter().filter(|(k, _)| *k == key).peekable();
        if same.peek().is_some() && !found.iter().any(|(known, _)| *known == id) {
            found.push((id, same.any(|(_, name)| written_alike(name, title))));
        }
    }
    if found.iter().any(|(_, alike)| *alike) {
        found.retain(|(_, alike)| *alike);
    }
    found.truncate(MAX_SEARCH);
    found.into_iter().map(|(id, _)| id).collect()
}

/// Store ids of the search answer whose title starts with one of the names (as whole words), games and add-ons only;
/// only the exact titles when there are any.
fn suggested(data: &Value, names: &[String]) -> Vec<String> {
    // A product named exactly like the wish wins: the base game does not reserve its editions and add-ons, which
    // would then be held for the wishes of those editions (one game per product, 1.1.4).
    let exact = named(data, names);
    if !exact.is_empty() {
        return exact;
    }
    let names: Vec<Vec<String>> = names
        .iter()
        .map(|name| match_words(name))
        .filter(|name| !name.is_empty())
        .collect();
    let mut ids: Vec<String> = vec![];
    for (id, title, kind) in answered(data) {
        let id = id.to_ascii_uppercase();
        let title = match_words(title);
        if valid_id(&id)
            && matches!(kind, "Game" | "Durable")
            && names.iter().any(|name| title.starts_with(name))
            && !ids.contains(&id)
        {
            ids.push(id);
        }
    }
    ids.truncate(MAX_SEARCH);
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
        // Only UTC: an offset or a missing zone is no catalog time.
        assert_eq!(time_of(&json!("2027-01-07T09:59:59+01:00")), None);
        assert_eq!(time_of(&json!("2027-01-07T09:59:59")), None);
        assert_eq!(time_of(&json!("2027-01-07T09:59:59.Z")), None);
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
        // The exact title wins: the base game (its keys name the standard edition) holds no edition or add-on.
        assert_eq!(
            suggested(
                &answer,
                &[
                    "forza horizon 5".into(),
                    "forza horizon 5 standard edition".into()
                ]
            ),
            ["9NKX70BBCDRN"]
        );
    }

    /// 1.6.2: the store finds a title only by its exact beginning, signs included.
    #[test]
    fn the_search_finds_titles_with_signs_and_other_numbers() {
        const STORE: [&str; 16] = [
            "DARK SOULS: REMASTERED",
            "DARK SOULS™ III",
            "Street Fighter 30th Anniversary Collection",
            "Street Fighter™ 6",
            "Dragon's Dogma 2",
            "Ghostrunner 2 Brutal Edition",
            "Diablo® IV",
            "Tony Hawk's™ Pro Skater™ 1 + 2",
            "Tony Hawk's™ Pro Skater™ 3 + 4",
            "Call of Duty®",
            "Call of Duty®: Black Ops 4",
            "Call of Duty®: Black Ops Cold War",
            "Call of Duty®: Modern Warfare® 3",
            "Call of Duty®: Modern Warfare® II",
            "Call of Duty®: Modern Warfare® III",
            "Forza Horizon 5",
        ];
        // At most three titles an answer, so the walk has to go on.
        let ask = |text: &str| -> Vec<&str> {
            STORE
                .into_iter()
                .filter(|title| title.to_lowercase().starts_with(&text.to_lowercase()))
                .take(3)
                .collect()
        };
        let find = |name: &str| {
            let mut texts = Texts::new(name);
            while let Some(text) = texts.next() {
                let titles = ask(&text);
                if let Some(hit) = titles
                    .iter()
                    .find(|title| match_words(title) == match_words(name))
                {
                    return Some((*hit, texts.asked.len()));
                }
                texts.learn(titles.into_iter());
            }
            None
        };
        for (name, title) in [
            ("Dark Souls III", "DARK SOULS™ III"),
            ("Street Fighter VI", "Street Fighter™ 6"),
            ("Dragon's Dogma II", "Dragon's Dogma 2"),
            (
                "Ghostrunner II: Brutal Edition",
                "Ghostrunner 2 Brutal Edition",
            ),
            ("Diablo 4", "Diablo® IV"),
            (
                "Tony Hawk's Pro Skater 3 + 4",
                "Tony Hawk's™ Pro Skater™ 3 + 4",
            ),
            (
                "Call of Duty: Modern Warfare III",
                "Call of Duty®: Modern Warfare® III",
            ),
        ] {
            assert_eq!(find(name).map(|(title, _)| title), Some(title), "{name}");
        }
        assert_eq!(find("Forza Horizon 5"), Some(("Forza Horizon 5", 1)));
        assert_eq!(find("Starfield"), None);
        assert_eq!(find("Call of Duty: Ghosts"), None);
    }

    #[test]
    fn every_sku_counts_and_the_cheapest_euro_offer_wins() {
        let mut two = catalog("Game");
        let mut dollars = two["DisplaySkuAvailabilities"][0].clone();
        dollars["Sku"]["SkuId"] = json!("0001");
        dollars["Availabilities"][0]["OrderManagementData"]["Price"]["CurrencyCode"] = json!("USD");
        let mut cheaper = two["DisplaySkuAvailabilities"][0].clone();
        cheaper["Sku"]["SkuId"] = json!("0020");
        cheaper["Availabilities"][0]["OrderManagementData"]["Price"] =
            json!({"CurrencyCode": "EUR", "ListPrice": 24.99, "MSRP": 59.99});
        two["DisplaySkuAvailabilities"] =
            json!([dollars, two["DisplaySkuAvailabilities"][0], cheaper]);
        let quote = parse(&two, "DE", NOW).unwrap().offers.remove(0);
        // Its own regular price, not the highest of all SKUs.
        assert_eq!(
            (quote.id.as_str(), quote.cents, quote.list_cents),
            ("0020", 2499, Some(5999))
        );
    }

    #[test]
    fn malformed_restrictions_never_count_as_unrestricted() {
        fn first(product: &mut Value) -> &mut Value {
            &mut product["DisplaySkuAvailabilities"][0]["Availabilities"][0]
        }
        for (field, value) in [
            ("EndDate", json!("2027-01-07T09:59:59+05:00")),
            ("EndDate", json!("someday")),
            ("EndDate", json!("9998-invalid")),
            ("EndDate", json!("2027-02-31T00:00:00Z")),
            ("StartDate", json!(17)),
            ("StartDate", json!("9998-12-30T00:00:00.0000000Z")),
        ] {
            let mut odd = catalog("Game");
            first(&mut odd)["Conditions"][field] = value;
            assert!(parse(&odd, "DE", NOW).unwrap().offers.is_empty(), "{field}");
        }
        let mut odd = catalog("Game");
        first(&mut odd)["Conditions"]["ClientConditions"]["AllowedPlatforms"] =
            json!("Windows.Xbox");
        assert!(parse(&odd, "DE", NOW).unwrap().offers.is_empty());
        let mut odd = catalog("Game");
        first(&mut odd)["OrderManagementData"]["Price"]["CurrencyCode"] = json!("EURX");
        assert!(parse(&odd, "DE", NOW).unwrap().offers.is_empty());
        // A regular price with an end keeps the end: the offer is gone after it, discount or not.
        let mut ending = catalog("Game");
        first(&mut ending)["OrderManagementData"]["Price"]["MSRP"] = json!(27.99);
        let quote = parse(&ending, "DE", NOW).unwrap().offers.remove(0);
        assert_eq!((quote.list_cents, quote.until), (None, Some(1_799_315_999)));
        let mut odd = catalog("Game");
        odd["DisplaySkuAvailabilities"][0]["Sku"]["Properties"]["IsTrial"] = json!("true");
        assert!(parse(&odd, "DE", NOW).unwrap().offers.is_empty());
        let mut odd = catalog("Game");
        odd["DisplaySkuAvailabilities"][0]["Sku"]["SkuId"] = json!("x".repeat(1000));
        assert!(parse(&odd, "DE", NOW).unwrap().offers.is_empty());
    }
}
