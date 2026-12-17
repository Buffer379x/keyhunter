use super::{Availability, Product, Quote, title_key};
use crate::{pricing, settings};
use scraper::{ElementRef, Html, Selector};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;
use url::Url;

#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub(crate) struct Rules {
    pub name: Option<Rule>,
    pub price: Option<Rule>,
    pub currency: Option<Rule>,
    pub availability: Option<Rule>,
    pub region: Option<Rule>,
    pub platform: Option<Rule>,
    pub product_id: Option<Rule>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub(crate) struct Rule {
    pub css: Option<String>,
    pub attr: Option<String>,
    pub script: Option<String>,
    pub pointer: Option<String>,
}

impl Rules {
    pub(crate) fn validate(&self) -> bool {
        [
            &self.name,
            &self.price,
            &self.currency,
            &self.availability,
            &self.region,
            &self.platform,
            &self.product_id,
        ]
        .into_iter()
        .flatten()
        .all(Rule::valid)
    }
}

impl Rule {
    fn valid(&self) -> bool {
        let valid_selector =
            |value: &str| value.chars().count() <= 200 && Selector::parse(value).is_ok();
        match (&self.css, &self.attr, &self.script, &self.pointer) {
            (Some(css), attr, None, None) => {
                valid_selector(css) && attr.as_ref().is_none_or(|attr| !attr.trim().is_empty())
            }
            (None, None, Some(script), Some(pointer)) => {
                valid_selector(script)
                    && pointer.chars().count() <= 200
                    && (pointer.is_empty() || pointer.starts_with('/'))
                    && pointer.match_indices('~').all(|(index, _)| {
                        matches!(pointer.as_bytes().get(index + 1), Some(b'0' | b'1'))
                    })
            }
            _ => false,
        }
    }

    fn read(&self, document: &Html) -> Option<String> {
        if let Some(css) = &self.css {
            let selector = Selector::parse(css).ok()?;
            let element = document.select(&selector).next()?;
            return if let Some(attr) = &self.attr {
                text(element.value().attr(attr)?)
            } else {
                text(&element.text().collect::<String>())
            };
        }
        let selector = Selector::parse(self.script.as_deref()?).ok()?;
        let script = document.select(&selector).next()?;
        let value: Value = serde_json::from_str(&script.text().collect::<String>()).ok()?;
        json_text(value.pointer(self.pointer.as_deref()?)?)
    }
}

#[derive(Debug)]
pub(super) struct Parsed {
    pub product: Product,
    pub field_sources: BTreeMap<String, String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum ReadError {
    NotEur,
    NoProductData,
}

type Field<T> = (T, &'static str);

const RULE: &str = "rule";
const JSON_LD: &str = "json_ld";
const META: &str = "meta";
const TITLE: &str = "title";
const URL_PATH: &str = "url";

pub(super) fn parse(
    url: &Url,
    html: &str,
    rules: &Rules,
    purchase_country: &str,
) -> Result<Parsed, ReadError> {
    let document = Html::parse_document(html);
    let read = |rule: &Option<Rule>| rule.as_ref()?.read(&document);
    let schema = json_ld_product(&document);
    let (name, name_source) = read(&rules.name)
        .filter(|name| valid_name(name))
        .map(|name| (name, RULE))
        .or_else(|| {
            schema
                .as_ref()
                .and_then(product_name)
                .map(|name| (name, JSON_LD))
        })
        .or_else(|| {
            meta(
                &document,
                &[
                    r#"[property="og:title"],[name="og:title"]"#,
                    r#"[itemprop~="name"]"#,
                ],
            )
            .filter(|name| valid_name(name))
            .map(|name| (name, META))
        })
        .ok_or(ReadError::NoProductData)?;
    let (id, id_source) = read(&rules.product_id)
        .map(|id| (id, RULE))
        .or_else(|| schema.as_ref().and_then(product_id).map(|id| (id, JSON_LD)))
        .unwrap_or_else(|| (hex::encode(&crate::digest(url.path())[..8]), URL_PATH));
    let platform_rule = read(&rules.platform);
    let classified = classify_with_platform(&name, platform_rule.as_deref());
    let mut field_sources = BTreeMap::from([
        ("name".to_owned(), name_source.to_owned()),
        ("product_id".to_owned(), id_source.to_owned()),
    ]);
    if platform_rule.is_some() {
        field_sources.insert("platform".to_owned(), RULE.to_owned());
    } else if classified.has_platform {
        field_sources.insert("platform".to_owned(), TITLE.to_owned());
    }
    let explicit_region = read(&rules.region);
    let (region, region_source) = if let Some(label) = explicit_region {
        let words = title_key(&label);
        (
            Some(normalize_region(&words, true).unwrap_or(Region {
                label,
                activation: Activation::Unknown,
            })),
            RULE,
        )
    } else {
        (
            classified
                .region
                .zip(classified.activation)
                .map(|(label, activation)| Region { label, activation }),
            TITLE,
        )
    };
    if region.is_some() {
        field_sources.insert("region".to_owned(), region_source.to_owned());
    }
    let allowed = region.as_ref().map_or_else(Vec::new, Region::allowed);
    let activation_from_title = region_source == TITLE && !allowed.is_empty();

    let mut schema_offers = Vec::new();
    if let Some(schema) = &schema {
        json_offers(&schema["offers"], None, None, &mut schema_offers);
    }
    let prices = read_prices(
        schema_offers,
        html_offer(&document),
        read(&rules.price).and_then(|value| price_text(&value)),
        read(&rules.currency),
        read(&rules.availability).as_deref().and_then(stock),
    )?;
    if let Some((price, currency)) = prices.sources {
        field_sources.insert("price".to_owned(), price.to_owned());
        field_sources.insert("currency".to_owned(), currency.to_owned());
    }
    if let Some((_, source)) = prices.stock {
        field_sources.insert("availability".to_owned(), source.to_owned());
    }
    Ok(Parsed {
        product: Product {
            id,
            name,
            title: classified.title,
            platform_ids: classified.platform_ids,
            platform_unknown: classified.platform_unknown,
            key_game: classified.key_game,
            addon: classified.addon,
            region: region.map(|region| region.label),
            allowed,
            blocked: Vec::new(),
            activation_from_title,
            purchase_country: (!prices.quotes.is_empty()).then(|| purchase_country.to_owned()),
            offers: prices.quotes,
            availability: match prices.stock.map(|(stock, _)| stock) {
                Some(Stock::In) => Availability::InStock,
                Some(Stock::Out) => Availability::SoldOut,
                _ => Availability::Unknown,
            },
        },
        field_sources,
    })
}

/// Longest text taken from a shop page (name, offer id, seller, region, rule values). Longer values are dropped, so a
/// page cannot fill `offer_link.latest` and the price history with huge strings.
const FIELD_LIMIT: usize = 300;

fn text(value: &str) -> Option<String> {
    let value = value.trim();
    (!value.is_empty() && value.chars().nth(FIELD_LIMIT).is_none()).then(|| value.to_owned())
}

fn json_text(value: &Value) -> Option<String> {
    match value {
        Value::String(value) => text(value),
        Value::Number(value) => Some(value.to_string()),
        _ => None,
    }
}

fn valid_name(value: &str) -> bool {
    !value.is_empty() && value.chars().count() <= FIELD_LIMIT
}

fn product_name(product: &Value) -> Option<String> {
    text(product["name"].as_str()?).filter(|name| valid_name(name))
}

fn product_id(product: &Value) -> Option<String> {
    [
        "sku",
        "productID",
        "mpn",
        "gtin",
        "gtin8",
        "gtin12",
        "gtin13",
        "gtin14",
        "gtin17",
    ]
    .into_iter()
    .find_map(|field| json_text(&product[field]))
}

fn json_ld_product(document: &Html) -> Option<Value> {
    let selector =
        Selector::parse(r#"script[type="application/ld+json"]"#).expect("static selector");
    let mut unnamed = None;
    for script in document.select(&selector) {
        let Ok(value) = serde_json::from_str::<Value>(&script.text().collect::<String>()) else {
            continue;
        };
        let product = product_node(&value, &mut unnamed);
        if product.is_some() {
            return product.cloned();
        }
    }
    unnamed
}

fn product_node<'a>(value: &'a Value, unnamed: &mut Option<Value>) -> Option<&'a Value> {
    if schema_type(value, "Product") {
        if product_name(value).is_some() {
            return Some(value);
        }
        if unnamed.is_none() {
            *unnamed = Some(value.clone());
        }
    }
    if let Some(nodes) = value.as_array().or_else(|| value["@graph"].as_array()) {
        return nodes.iter().find_map(|node| product_node(node, unnamed));
    }
    value
        .get("@graph")
        .and_then(|graph| product_node(graph, unnamed))
}

fn schema_term(value: &str) -> &str {
    value
        .strip_prefix("https://schema.org/")
        .or_else(|| value.strip_prefix("http://schema.org/"))
        .unwrap_or(value)
}

fn schema_type(value: &Value, expected: &str) -> bool {
    let matches = |kind: &Value| {
        kind.as_str()
            .is_some_and(|kind| schema_term(kind) == expected)
    };
    let kind = &value["@type"];
    matches(kind)
        || kind
            .as_array()
            .is_some_and(|kinds| kinds.iter().any(matches))
}

fn meta(document: &Html, queries: &[&str]) -> Option<String> {
    queries.iter().find_map(|query| {
        let selector = Selector::parse(query).expect("static selector");
        document.select(&selector).find_map(meta_value)
    })
}

fn meta_value(element: ElementRef<'_>) -> Option<String> {
    ["content", "href", "value"]
        .into_iter()
        .find_map(|attr| element.value().attr(attr).and_then(text))
        .or_else(|| text(&element.text().collect::<String>()))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Stock {
    In,
    Out,
    Preorder,
}

fn stock(value: &str) -> Option<Stock> {
    let key = title_key(schema_term(value.trim()));
    if [
        "out of stock",
        "sold out",
        "nicht verfügbar",
        "nicht mehr verfügbar",
        "nicht auf lager",
        "ausverkauft",
        "nicht lieferbar",
        "unavailable",
    ]
    .into_iter()
    .any(|phrase| has_phrase(&key, phrase))
        || matches!(key.as_str(), "outofstock" | "soldout" | "discontinued")
    {
        Some(Stock::Out)
    } else if ["pre order", "pre sale", "vorbestellung", "vorbestellbar"]
        .into_iter()
        .any(|phrase| has_phrase(&key, phrase))
        || matches!(key.as_str(), "preorder" | "presale")
    {
        Some(Stock::Preorder)
    } else if ["in stock", "auf lager", "verfügbar", "lieferbar"]
        .into_iter()
        .any(|phrase| has_phrase(&key, phrase))
        || matches!(
            key.as_str(),
            "instock" | "limitedavailability" | "onlineonly"
        )
    {
        Some(Stock::In)
    } else {
        None
    }
}

#[derive(Default)]
struct Offer {
    cents: Option<i64>,
    currency: Option<String>,
    stock: Option<Stock>,
    id: Option<String>,
    seller: Option<String>,
}

fn html_offer(document: &Html) -> Offer {
    Offer {
        cents: meta(
            document,
            &[
                r#"[property="product:price:amount"],[name="product:price:amount"]"#,
                r#"[property="og:price:amount"],[name="og:price:amount"]"#,
                r#"[itemprop~="price"]"#,
            ],
        )
        .as_deref()
        .and_then(price_text),
        currency: meta(
            document,
            &[
                r#"[property="product:price:currency"],[name="product:price:currency"]"#,
                r#"[property="og:price:currency"],[name="og:price:currency"]"#,
                r#"[itemprop~="priceCurrency"]"#,
            ],
        ),
        stock: meta(
            document,
            &[
                r#"[property="product:availability"],[name="product:availability"]"#,
                r#"[property="og:availability"],[name="og:availability"]"#,
                r#"[itemprop~="availability"]"#,
            ],
        )
        .as_deref()
        .and_then(stock),
        ..Offer::default()
    }
}

fn json_offers(
    node: &Value,
    inherited_currency: Option<&str>,
    inherited_stock: Option<Stock>,
    output: &mut Vec<Offer>,
) {
    if let Some(nodes) = node.as_array() {
        for node in nodes {
            json_offers(node, inherited_currency, inherited_stock, output);
        }
        return;
    }
    let aggregate = schema_type(node, "AggregateOffer")
        || (node["@type"].is_null()
            && (node.get("lowPrice").is_some() || node.get("offers").is_some()));
    if !node.is_object() || (!aggregate && !node["@type"].is_null() && !schema_type(node, "Offer"))
    {
        return;
    }
    let currency = node["priceCurrency"].as_str().and_then(text);
    let stock = node["availability"]
        .as_str()
        .and_then(stock)
        .or(inherited_stock);
    let spec = &node["priceSpecification"];
    let spec_prices = spec
        .as_array()
        .map_or_else(|| std::slice::from_ref(spec), Vec::as_slice);
    let spec_price = spec_prices.iter().find_map(|spec| {
        Some((
            json_price(&spec["price"])?,
            spec["priceCurrency"].as_str().and_then(text),
        ))
    });
    let direct = if aggregate {
        json_price(&node["lowPrice"]).or_else(|| json_price(&node["price"]))
    } else {
        json_price(&node["price"])
    };
    let (cents, spec_currency) = direct.map_or_else(
        || spec_price.map_or((None, None), |(cents, currency)| (Some(cents), currency)),
        |cents| (Some(cents), None),
    );
    let currency = currency
        .or(spec_currency)
        .or_else(|| inherited_currency.map(str::to_owned));
    if aggregate {
        let start = output.len();
        json_offers(&node["offers"], currency.as_deref(), stock, output);
        if output[start..].iter().any(|offer| offer.cents.is_some()) {
            return;
        }
    }
    output.push(Offer {
        cents,
        currency,
        stock,
        id: json_text(&node["url"]).or_else(|| json_text(&node["sku"])),
        seller: json_text(&node["seller"]).or_else(|| json_text(&node["seller"]["name"])),
    });
}

fn json_price(value: &Value) -> Option<i64> {
    match value {
        Value::String(value) => price_text(value),
        Value::Number(value) => {
            let number = value.to_string();
            let (whole, fraction) = number.split_once('.').unwrap_or((&number, ""));
            decimal_cents(whole, fraction)
        }
        _ => None,
    }
}

fn price_text(value: &str) -> Option<i64> {
    let value = value.trim().trim_matches('€').trim();
    let mut whole = value;
    let mut fraction = "";
    if let Some((integer, decimals)) = value.rsplit_once(['.', ',']) {
        let separator = value.as_bytes()[integer.len()] as char;
        if decimals.len() <= 2 || integer.contains(if separator == '.' { ',' } else { '.' }) {
            whole = integer;
            fraction = decimals;
        }
    }
    let whole = grouped_digits(whole)?;
    decimal_cents(&whole, fraction)
}

fn grouped_digits(value: &str) -> Option<String> {
    let Some(separator) = value
        .chars()
        .find(|c| matches!(c, '.' | ',' | ' ' | '\u{a0}' | '\u{202f}'))
    else {
        return Some(value.to_owned());
    };
    let mut groups = value.split(separator);
    let first = groups.next()?;
    if !(1..=3).contains(&first.len()) {
        return None;
    }
    let mut result = first.to_owned();
    for group in groups {
        if group.len() != 3 {
            return None;
        }
        result.push_str(group);
    }
    Some(result)
}

fn decimal_cents(whole: &str, fraction: &str) -> Option<i64> {
    let fraction = fraction.trim_end_matches('0');
    if whole.is_empty()
        || fraction.len() > 2
        || !whole
            .bytes()
            .chain(fraction.bytes())
            .all(|byte| byte.is_ascii_digit())
    {
        return None;
    }
    let cents = whole.parse::<i64>().ok()?.checked_mul(100)?.checked_add(
        fraction.parse::<i64>().unwrap_or_default() * if fraction.len() == 1 { 10 } else { 1 },
    )?;
    pricing::valid_cents(cents).then_some(cents)
}

struct Prices {
    quotes: Vec<Quote>,
    stock: Option<Field<Stock>>,
    sources: Option<(&'static str, &'static str)>,
}

fn read_prices(
    schema: Vec<Offer>,
    meta: Offer,
    price_rule: Option<i64>,
    currency_rule: Option<String>,
    stock_rule: Option<Stock>,
) -> Result<Prices, ReadError> {
    let schema_currency = common_currency(&schema).map(|currency| (currency.to_owned(), JSON_LD));
    let meta_currency = meta
        .currency
        .as_ref()
        .map(|currency| (currency.clone(), META));
    let schema_stock = best_stock(&schema).map(|stock| (stock, JSON_LD));
    let meta_stock = meta.stock.map(|stock| (stock, META));
    let (rows, source, fallback_currency, fallback_stock) = if let Some(cents) = price_rule {
        (
            vec![Offer {
                cents: Some(cents),
                ..Offer::default()
            }],
            RULE,
            schema_currency.or(meta_currency),
            schema_stock.or(meta_stock),
        )
    } else if schema.iter().any(|offer| offer.cents.is_some()) {
        (schema, JSON_LD, meta_currency, meta_stock)
    } else {
        (
            vec![Offer {
                stock: None,
                ..meta
            }],
            META,
            schema_currency,
            schema_stock.or(meta_stock),
        )
    };
    let stock_rule = stock_rule.map(|stock| (stock, RULE));
    let currency_rule = currency_rule.map(|currency| (currency, RULE));
    let mut saw_eur = false;
    let mut saw_foreign = false;
    let mut eur_stock = None;
    let mut quoted_stock = None;
    let mut quotes = Vec::new();
    for offer in rows {
        let Some(cents) = offer.cents else { continue };
        let own_currency = offer.currency.map(|currency| (currency, source));
        let Some((currency, currency_source)) = currency_rule
            .as_ref()
            .or(own_currency.as_ref())
            .or(fallback_currency.as_ref())
        else {
            continue;
        };
        if !currency.eq_ignore_ascii_case("EUR") && currency != "€" {
            saw_foreign = true;
            continue;
        }
        saw_eur = true;
        let stock = stock_rule
            .or(offer.stock.map(|stock| (stock, source)))
            .or(fallback_stock);
        if let Some((state, _)) = stock
            && eur_stock.is_none_or(|(current, _)| stock_order(state) > stock_order(current))
        {
            eur_stock = stock;
        }
        if matches!(stock, Some((Stock::Out | Stock::Preorder, _))) {
            continue;
        }
        quoted_stock = quoted_stock.or(stock);
        quotes.push((
            Quote {
                id: offer.id.unwrap_or_else(|| "lowest".to_owned()),
                cents,
                seller: offer.seller,
                ..Default::default()
            },
            *currency_source,
            stock.is_some(),
        ));
    }
    if !saw_eur && saw_foreign {
        return Err(ReadError::NotEur);
    }
    let stock = if quotes.is_empty() {
        stock_rule.or(eur_stock).or(schema_stock).or(meta_stock)
    } else {
        quoted_stock
    };
    if quotes.is_empty() && stock.is_none() {
        return Err(ReadError::NoProductData);
    }
    quotes.sort_by_key(|(quote, _, _)| quote.cents);
    let mut seen = std::collections::BTreeSet::new();
    quotes.retain(|(quote, _, in_stock)| {
        (quoted_stock.is_none() || *in_stock) && seen.insert(quote.id.clone())
    });
    quotes.truncate(20);
    Ok(Prices {
        sources: quotes.first().map(|(_, currency, _)| (source, *currency)),
        quotes: quotes.into_iter().map(|(quote, _, _)| quote).collect(),
        stock,
    })
}

fn best_stock(offers: &[Offer]) -> Option<Stock> {
    offers
        .iter()
        .filter_map(|offer| offer.stock)
        .max_by_key(|stock| stock_order(*stock))
}

fn stock_order(stock: Stock) -> u8 {
    match stock {
        Stock::In => 2,
        Stock::Out => 1,
        Stock::Preorder => 0,
    }
}

fn common_currency(offers: &[Offer]) -> Option<&str> {
    let mut currencies = offers.iter().filter_map(|offer| offer.currency.as_deref());
    let first = currencies.next()?;
    currencies
        .all(|currency| currency.eq_ignore_ascii_case(first))
        .then_some(first)
}

#[derive(Debug)]
pub(super) struct Classified {
    pub title: String,
    pub platform_ids: Vec<i64>,
    pub platform_unknown: bool,
    pub key_game: bool,
    pub addon: bool,
    pub region: Option<String>,
    has_platform: bool,
    activation: Option<Activation>,
}

pub(super) fn classify(name: &str) -> Classified {
    classify_with_platform(name, None)
}

const PLATFORMS: &[&str] = &[
    "xbox series x s",
    "xbox series x",
    "xbox series s",
    "xbox series",
    "series x s",
    "series x",
    "series s",
    "xbox one x",
    "xbox one s",
    "xbox one",
    "xbox 360",
    "xbox live",
    "xbox",
    "windows 11",
    "windows 10",
    "windows",
    "pc",
    "steam",
];
const NOT_A_KEY: &[&str] = &[
    "account",
    "konto",
    "gift",
    "gift card",
    "giftcard",
    "upgrade",
    "points",
    "credits",
    "coins",
    "currency",
    "subscription",
    "membership",
    "game pass",
    "abo",
    "card",
];
const ADDONS: &[&str] = &[
    "dlc",
    "add on",
    "addon",
    "season pass",
    "expansion",
    "erweiterung",
    "pack",
];

fn classify_with_platform(name: &str, platform_rule: Option<&str>) -> Classified {
    let words = title_key(name);
    let platform = platform_rule.map_or_else(|| words.clone(), title_key);
    let xbox = has_phrase(&platform, "xbox");
    let platform_ids: Vec<_> = [
        (
            169,
            has_phrase(&platform, "xbox series")
                || (xbox
                    && ["series x", "series s"]
                        .into_iter()
                        .any(|phrase| has_phrase(&platform, phrase))),
        ),
        (49, has_phrase(&platform, "xbox one")),
        (12, has_phrase(&platform, "xbox 360")),
    ]
    .into_iter()
    .filter_map(|(id, found)| found.then_some(id))
    .collect();
    let platform_unknown = xbox && platform_ids.is_empty();
    let has_platform = xbox
        || ["pc", "windows", "steam"]
            .into_iter()
            .any(|phrase| has_phrase(&platform, phrase));
    let has_addon = ADDONS.iter().any(|phrase| {
        if *phrase != "pack" {
            return has_phrase(&words, phrase);
        }
        words.match_indices(" pack").any(|(start, pack)| {
            matches!(words.as_bytes().get(start + pack.len()), None | Some(b' '))
                && !title_without_metadata(trim_leading_metadata(&words[..start]))
                    .0
                    .is_empty()
        })
    });
    let display = title_key(&without_brackets(name));
    let (title, _) = title_without_metadata(trim_leading_metadata(&display));
    let (_, region) = title_without_metadata(&words);
    let (label, activation) = region.map_or((None, None), |region| {
        (Some(region.label), Some(region.activation))
    });
    let key = xbox
        && !title.is_empty()
        && (["key", "code", "xbox live"]
            .into_iter()
            .any(|phrase| has_phrase(&words, phrase))
            || has_phrase(&platform, "xbox live"))
        && !NOT_A_KEY.iter().any(|phrase| has_phrase(&words, phrase));
    Classified {
        title,
        platform_ids,
        platform_unknown,
        key_game: key && !has_addon,
        addon: key && has_addon,
        has_platform,
        region: label,
        activation,
    }
}

fn has_phrase(words: &str, phrase: &str) -> bool {
    words.match_indices(phrase).any(|(position, _)| {
        (position == 0 || words.as_bytes()[position - 1] == b' ')
            && matches!(
                words.as_bytes().get(position + phrase.len()),
                None | Some(b' ')
            )
    })
}

fn without_brackets(name: &str) -> String {
    let mut result = String::new();
    let mut group = String::new();
    let mut depth = 0;
    for c in name.chars() {
        match c {
            '(' | '[' | '{' => {
                if depth == 0 {
                    group.clear();
                    result.push(' ');
                }
                depth += 1;
            }
            ')' | ']' | '}' if depth > 0 => {
                depth -= 1;
                if depth == 0 && has_phrase(&title_key(&group), "edition") {
                    result.push_str(&group);
                    result.push(' ');
                }
            }
            _ if depth > 0 => group.push(c),
            _ => result.push(c),
        }
    }
    result
}

fn trim_leading_metadata(mut name: &str) -> &str {
    while let Some(rest) = PLATFORMS
        .iter()
        .copied()
        .chain(["key", "code"])
        .find_map(|label| name.strip_prefix(label)?.strip_prefix(' '))
    {
        name = rest;
    }
    name
}

fn title_without_metadata(mut name: &str) -> (String, Option<Region>) {
    let mut region = None;
    while !name.is_empty() {
        if let Some(prefix) = PLATFORMS
            .iter()
            .copied()
            .chain([
                "digital key",
                "digital code",
                "game key",
                "activation key",
                "digital download code",
                "download code",
                "digital download",
                "key",
                "code",
                "region",
            ])
            .chain(ADDONS.iter().copied())
            .find_map(|suffix| phrase_suffix(name, suffix))
        {
            name = prefix;
            continue;
        }
        let mut starts: Vec<_> = name
            .rmatch_indices(' ')
            .take(5)
            .map(|(position, _)| position + 1)
            .collect();
        if starts.len() < 5 {
            starts.push(0);
        }
        let candidate = starts.into_iter().rev().find_map(|start| {
            let prefix = name[..start].trim_end();
            let suffix = &name[start..];
            let normalized = normalize_region(suffix, false)?;
            // A country at the end of the actual title may follow a preposition, as in The Last of Us.
            if matches!(normalized.activation, Activation::Country(_))
                && prefix.rsplit_once(' ').is_some_and(|(rest, last)| {
                    matches!(last, "of" | "in" | "with" | "to" | "for" | "from")
                        && !rest.ends_with(" key")
                        && !rest.ends_with(" code")
                })
            {
                return None;
            }
            Some((prefix, normalized))
        });
        let Some((prefix, found)) = candidate else {
            break;
        };
        if region.is_none() {
            region = Some(found);
        }
        name = prefix;
    }
    (name.to_owned(), region)
}

fn phrase_suffix<'a>(title: &'a str, phrase: &str) -> Option<&'a str> {
    let prefix = title.strip_suffix(phrase)?;
    if prefix.is_empty() {
        Some(prefix)
    } else {
        prefix.strip_suffix(' ')
    }
}

#[derive(Debug)]
struct Region {
    label: String,
    activation: Activation,
}

#[derive(Debug)]
enum Activation {
    Global,
    Europe,
    LatinAmerica,
    Country(String),
    Unknown,
}

// Latin America as a regional activation label: Spanish- and Portuguese-speaking
// Latin America plus Haiti. Market matching remains independent of activation.
const LATIN_AMERICA: &[&str] = &[
    "AR", "BO", "BR", "CL", "CO", "CR", "CU", "DO", "EC", "GT", "HN", "HT", "MX", "NI", "PA", "PE",
    "PY", "SV", "UY", "VE",
];

impl Region {
    fn allowed(&self) -> Vec<String> {
        match &self.activation {
            Activation::Global => settings::COUNTRY_CODES
                .split_whitespace()
                .map(str::to_owned)
                .collect(),
            Activation::Europe => pricing::EU.into_iter().map(str::to_owned).collect(),
            Activation::LatinAmerica => LATIN_AMERICA
                .iter()
                .map(|code| (*code).to_owned())
                .collect(),
            Activation::Country(code) => vec![code.clone()],
            Activation::Unknown => Vec::new(),
        }
    }
}

const COUNTRIES: &[(&str, &str, &[&str])] = &[
    ("AR", "Argentina", &["argentina", "argentinien"]),
    ("AT", "Austria", &["austria", "österreich"]),
    ("AU", "Australia", &["australia", "australien"]),
    ("BE", "Belgium", &["belgium", "belgien"]),
    ("BO", "Bolivia", &["bolivia", "bolivien"]),
    ("BR", "Brazil", &["brazil", "brasil", "brasilien"]),
    ("CA", "Canada", &["canada", "kanada"]),
    ("CH", "Switzerland", &["switzerland", "schweiz"]),
    ("CL", "Chile", &["chile"]),
    ("CN", "China", &["china"]),
    ("CO", "Colombia", &["colombia", "kolumbien"]),
    ("CR", "Costa Rica", &["costa rica"]),
    ("CU", "Cuba", &["cuba", "kuba"]),
    ("DE", "Germany", &["germany", "deutschland"]),
    (
        "DO",
        "Dominican Republic",
        &["dominican republic", "dominikanische republik"],
    ),
    ("EC", "Ecuador", &["ecuador"]),
    ("EG", "Egypt", &["egypt", "ägypten"]),
    ("ES", "Spain", &["spain", "spanien", "españa"]),
    ("FR", "France", &["france", "frankreich"]),
    (
        "GB",
        "United Kingdom",
        &["united kingdom", "uk", "u k", "great britain"],
    ),
    ("GT", "Guatemala", &["guatemala"]),
    ("HN", "Honduras", &["honduras"]),
    ("HT", "Haiti", &["haiti"]),
    ("IN", "India", &["india", "indien"]),
    ("IT", "Italy", &["italy", "italien", "italia"]),
    ("JP", "Japan", &["japan"]),
    ("KR", "South Korea", &["korea", "south korea", "südkorea"]),
    ("MX", "Mexico", &["mexico", "mexiko", "méxico"]),
    ("NG", "Nigeria", &["nigeria"]),
    ("NI", "Nicaragua", &["nicaragua"]),
    ("NL", "Netherlands", &["netherlands", "niederlande"]),
    ("NZ", "New Zealand", &["new zealand", "neuseeland"]),
    ("PA", "Panama", &["panama", "panamá"]),
    ("PE", "Peru", &["peru", "perú"]),
    ("PL", "Poland", &["poland", "polen"]),
    ("PT", "Portugal", &["portugal"]),
    ("PY", "Paraguay", &["paraguay"]),
    ("RU", "Russia", &["russia", "russland"]),
    ("SV", "El Salvador", &["el salvador"]),
    ("TR", "Turkey", &["turkey", "türkiye", "türkei"]),
    ("UA", "Ukraine", &["ukraine"]),
    (
        "US",
        "United States",
        &[
            "united states",
            "united states of america",
            "usa",
            "u s",
            "u s a",
        ],
    ),
    ("UY", "Uruguay", &["uruguay"]),
    ("VE", "Venezuela", &["venezuela"]),
    ("ZA", "South Africa", &["south africa", "südafrika"]),
];

fn normalize_region(key: &str, explicit: bool) -> Option<Region> {
    let key = key.strip_suffix(" only").unwrap_or(key);
    let (label, activation) = match key {
        "global" | "worldwide" => ("Global", Activation::Global),
        "europe" | "eu" | "europa" | "european union" => ("Europe", Activation::Europe),
        "latam" | "latin america" | "lateinamerika" => ("Latin America", Activation::LatinAmerica),
        "row" | "rest of the world" => ("Rest of the World", Activation::Unknown),
        "north america" => ("North America", Activation::Unknown),
        _ => {
            if let Some((code, label, _)) = COUNTRIES
                .iter()
                .find(|(code, _, names)| key.eq_ignore_ascii_case(code) || names.contains(&key))
            {
                return Some(Region {
                    label: (*label).to_owned(),
                    activation: Activation::Country((*code).to_owned()),
                });
            }
            if explicit && key.len() == 2 {
                let code = key.to_ascii_uppercase();
                if settings::valid_country(&code) {
                    return Some(Region {
                        label: code.clone(),
                        activation: Activation::Country(code),
                    });
                }
            }
            return None;
        }
    };
    Some(Region {
        label: label.to_owned(),
        activation,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const OFFER: &str = include_str!("fixtures/generic-offer.html");
    const AGGREGATE: &str = include_str!("fixtures/generic-aggregate.html");
    const META: &str = include_str!("fixtures/generic-meta.html");
    const RULES: &str = include_str!("fixtures/generic-rules.html");

    fn read(html: &str, rules: &Rules, market: &str) -> Result<Parsed, ReadError> {
        parse(
            &Url::parse("https://example.test/product/forza?view=full").unwrap(),
            html,
            rules,
            market,
        )
    }

    #[test]
    fn overlong_page_values_are_dropped_instead_of_stored() {
        let long = "x".repeat(FIELD_LIMIT + 1);
        let html = OFFER
            .replace("/offer/7", &format!("/offer/{long}"))
            .replace("\"game-sku\"", &format!("\"{long}\""))
            .replace("Synthetic Vendor", &long);
        let product = read(&html, &Rules::default(), "DE").unwrap().product;
        let offer = &product.offers[0];
        assert_eq!(offer.cents, 2392);
        assert_eq!(offer.id, "lowest");
        assert_eq!(offer.seller, None);
        assert!(product.id.chars().count() <= FIELD_LIMIT, "{}", product.id);
        let rules: Rules =
            serde_json::from_value(serde_json::json!({"region": {"css": "body"}})).unwrap();
        let body = OFFER.replace("</script>", &format!("</script><p>{long}</p>"));
        assert_eq!(
            read(&body, &rules, "DE").unwrap().product.region.as_deref(),
            Some("Europe")
        );
    }

    #[test]
    fn classifies_xbox_keys_separately_from_addons_accounts_and_pc_keys() {
        for (name, title, platforms, unknown, game, addon, region) in [
            (
                "Forza Horizon 5 (Xbox Series X|S / Xbox One) Xbox Live Key EUROPE",
                "forza horizon 5",
                &[169, 49][..],
                false,
                true,
                false,
                Some("Europe"),
            ),
            (
                "Forza Horizon 5 Premium Edition XBOX LIVE Key GLOBAL",
                "forza horizon 5 premium edition",
                &[],
                true,
                true,
                false,
                Some("Global"),
            ),
            (
                "Forza Horizon 5 (PC / Xbox Series X|S) Xbox Live Key ARGENTINA",
                "forza horizon 5",
                &[169],
                false,
                true,
                false,
                Some("Argentina"),
            ),
            (
                "Forza Horizon 5: Hot Wheels DLC Xbox Live Key EUROPE",
                "forza horizon 5 hot wheels",
                &[],
                true,
                false,
                true,
                Some("Europe"),
            ),
            (
                "Xbox Game Pass Ultimate 3 Months Key GLOBAL",
                "game pass ultimate 3 months",
                &[],
                true,
                false,
                false,
                Some("Global"),
            ),
            (
                "Forza Horizon 5 Xbox Account",
                "forza horizon 5 xbox account",
                &[],
                true,
                false,
                false,
                None,
            ),
            (
                "Forza Horizon 5 Steam Key GLOBAL",
                "forza horizon 5",
                &[],
                false,
                false,
                false,
                Some("Global"),
            ),
            (
                "Forza Horizon 5 (Xbox One / Series X|S, Windows 10) Code LATAM",
                "forza horizon 5",
                &[169, 49],
                false,
                true,
                false,
                Some("Latin America"),
            ),
            (
                "Forza Horizon 5 (Premium Edition) Xbox 360 Code UK",
                "forza horizon 5 premium edition",
                &[12],
                false,
                true,
                false,
                Some("United Kingdom"),
            ),
            (
                "Forza Horizon 5 Xbox One Game Pass Subscription Code US",
                "forza horizon 5 xbox one game pass subscription",
                &[49],
                false,
                false,
                false,
                Some("United States"),
            ),
            (
                "Rare Replay Xbox One Key",
                "rare replay",
                &[49],
                false,
                true,
                false,
                None,
            ),
            (
                "Xbox One - Rare Replay Global Digital Download Code",
                "rare replay",
                &[49],
                false,
                true,
                false,
                Some("Global"),
            ),
            (
                "The Last of Us Xbox One Code",
                "the last of us",
                &[49],
                false,
                true,
                false,
                None,
            ),
            (
                "Forza Horizon 5 Snow Pack Xbox One Key EU",
                "forza horizon 5 snow",
                &[49],
                false,
                false,
                true,
                Some("Europe"),
            ),
        ] {
            let got = classify(name);
            assert_eq!(got.title, title, "{name}");
            assert_eq!(got.platform_ids, platforms, "{name}");
            assert_eq!(got.platform_unknown, unknown, "{name}");
            assert_eq!(got.key_game, game, "{name}");
            assert_eq!(got.addon, addon, "{name}");
            assert_eq!(got.region.as_deref(), region, "{name}");
        }
    }

    #[test]
    fn offer_uses_json_ld_and_keeps_activation_separate_from_purchase_context() {
        let parsed = read(OFFER, &Rules::default(), "DE").unwrap();
        let product = parsed.product;
        assert_eq!(product.id, "game-sku");
        assert_eq!(product.title, "forza horizon 5");
        assert_eq!(product.allowed, crate::pricing::EU);
        assert!(product.activation_from_title);
        assert_eq!(product.purchase_country.as_deref(), Some("DE"));
        assert_eq!(product.offers[0].id, "/offer/7");
        assert_eq!(
            product.offers[0].seller.as_deref(),
            Some("Synthetic Vendor")
        );
        assert_eq!(product.offers[0].cents, 2392);
        assert_eq!(product.availability, Availability::InStock);
        assert_eq!(parsed.field_sources["price"], "json_ld");
        assert_eq!(parsed.field_sources["region"], "title");
    }

    #[test]
    fn aggregate_graph_reads_low_price_and_latin_america() {
        let parsed = read(AGGREGATE, &Rules::default(), "AR").unwrap();
        let product = parsed.product;
        assert_eq!(product.id, "4711");
        assert_eq!(product.offers[0].id, "lowest");
        assert_eq!(product.offers[0].cents, 129900);
        assert_eq!(product.activation("AR"), "confirmed");
        assert_eq!(product.activation("MX"), "confirmed");
        assert_eq!(product.activation("BR"), "confirmed");
        assert_eq!(product.activation("US"), "unknown");
        assert_eq!(product.activation("DE"), "unknown");
        assert_eq!(product.purchase_country.as_deref(), Some("AR"));
    }

    #[test]
    fn meta_can_fill_missing_json_ld_price_and_keeps_url_identity() {
        let parsed = read(META, &Rules::default(), "AT").unwrap();
        assert_eq!(parsed.product.title, "forza horizon 5 premium edition");
        assert_eq!(parsed.product.offers[0].cents, 2392);
        assert_eq!(parsed.product.availability, Availability::InStock);
        assert_eq!(parsed.product.activation("AR"), "confirmed");
        assert_eq!(parsed.product.activation("DE"), "confirmed");
        assert_eq!(parsed.field_sources["name"], "meta");
        assert_eq!(parsed.field_sources["price"], "meta");
        assert_eq!(parsed.field_sources["availability"], "meta");
        assert_eq!(parsed.field_sources["product_id"], "url");
        assert_eq!(parsed.product.id.len(), 16);
        let same = parse(
            &Url::parse("https://example.test/product/forza").unwrap(),
            META,
            &Rules::default(),
            "AT",
        )
        .unwrap();
        assert_eq!(parsed.product.id, same.product.id);
    }

    #[test]
    fn explicit_rules_override_fields_and_identify_region_provenance() {
        let rules: Rules = serde_json::from_value(serde_json::json!({
            "name": {"script": "script#data", "pointer": "/product/a~1b"},
            "price": {"css": ".amount"},
            "currency": {"css": ".amount", "attr": "data-currency"},
            "availability": {"css": ".availability"},
            "platform": {"css": "[data-platform]", "attr": "data-platform"},
            "region": {"css": "[data-region]", "attr": "data-region"},
            "product_id": {"script": "script#data", "pointer": "/product/id"}
        }))
        .unwrap();
        assert!(rules.validate());
        let parsed = read(RULES, &rules, "AR").unwrap();
        let product = parsed.product;
        assert_eq!(product.title, "forza horizon 5");
        assert_eq!(product.platform_ids, [169, 49]);
        assert!(!product.platform_unknown);
        assert!(product.key_game);
        assert_eq!(product.region.as_deref(), Some("Argentina"));
        assert_eq!(product.allowed, ["AR"]);
        assert!(!product.activation_from_title);
        assert_eq!(product.id, "44");
        assert_eq!(product.offers[0].cents, 1999);
        assert_eq!(product.availability, Availability::InStock);
        assert_eq!(parsed.field_sources.len(), 7);
        assert!(parsed.field_sources.values().all(|source| source == "rule"));
    }

    #[test]
    fn stock_states_can_be_read_without_a_usable_price() {
        for (html, availability) in [
            (
                include_str!("fixtures/generic-sold-out.html"),
                Availability::SoldOut,
            ),
            (
                include_str!("fixtures/generic-preorder.html"),
                Availability::Unknown,
            ),
        ] {
            let parsed = read(html, &Rules::default(), "DE").unwrap();
            assert_eq!(parsed.product.availability, availability);
            assert!(parsed.product.offers.is_empty());
            assert!(parsed.product.purchase_country.is_none());
        }
    }

    #[test]
    fn rejects_foreign_prices_and_missing_product_data() {
        assert_eq!(
            read(
                include_str!("fixtures/generic-not-eur.html"),
                &Rules::default(),
                "DE"
            )
            .unwrap_err(),
            ReadError::NotEur
        );
        assert_eq!(
            read(
                include_str!("fixtures/generic-empty.html"),
                &Rules::default(),
                "DE"
            )
            .unwrap_err(),
            ReadError::NoProductData
        );
    }

    #[test]
    fn nested_seller_offers_keep_the_cheapest_twenty_euro_quotes() {
        use serde_json::json;

        let mut offers: Vec<_> = (1..=24).rev().map(|price| json!({
            "@type": "Offer", "sku": price, "price": price, "seller": { "name": "Synthetic seller" },
        })).collect();
        offers.extend([
            json!({"@type": "Offer", "sku": "foreign", "price": "0.05", "priceCurrency": "USD"}),
            json!({"@type": "Offer", "sku": "preorder", "price": "0.10", "availability": "PreSale"}),
            json!({"@type": "Offer", "sku": "sold", "price": "0.20", "availability": "Discontinued"}),
        ]);
        let data = json!({
            "@type": "Product",
            "name": "Rare Replay Xbox One Key EURope",
            "offers": { "@type": "AggregateOffer", "offers": offers, "lowPrice": "0.01", "priceCurrency": "EUR", "availability": "InStock" }
        });
        let html = format!(r#"<script type="application/ld+json">{data}</script>"#);
        let product = read(&html, &Rules::default(), "DE").unwrap().product;
        assert_eq!(product.offers.len(), 20);
        for (price, quote) in (1..=20).zip(product.offers) {
            assert_eq!(quote.cents, price * 100);
            assert_eq!(quote.id, price.to_string());
            assert_eq!(quote.seller.as_deref(), Some("Synthetic seller"));
        }
    }

    #[test]
    fn an_unknown_stock_offer_cannot_supply_an_in_stock_price() {
        let data = serde_json::json!({
            "@type": "Product",
            "name": "Rare Replay Xbox One Key",
            "offers": [
                {"@type": "Offer", "price": "0.05", "priceCurrency": "EUR"},
                {"@type": "Offer", "price": 7, "priceCurrency": "EUR", "availability": "InStock"}
            ]
        });
        let html = format!(r#"<script type="application/ld+json">{data}</script>"#);
        let product = read(&html, &Rules::default(), "DE").unwrap().product;
        assert_eq!(product.availability, Availability::InStock);
        assert_eq!(product.offers.len(), 1);
        assert_eq!(product.offers[0].cents, 700);
    }

    #[test]
    fn euro_prices_require_a_currency_and_stock_stays_unknown_when_unspecified() {
        let html = |currency| {
            format!(
                r#"<meta property="og:title" content="Rare Replay Xbox One Key ROW"><meta itemprop="price" content="7,50">{currency}"#
            )
        };
        let rules = Rules::default();
        assert_eq!(
            read(&html(""), &rules, "DE").unwrap_err(),
            ReadError::NoProductData
        );
        let parsed = read(
            &html(r#"<meta itemprop="priceCurrency" content="EUR">"#),
            &rules,
            "DE",
        )
        .unwrap();
        assert_eq!(parsed.product.availability, Availability::Unknown);
        assert!(parsed.product.allowed.is_empty());
        assert!(!parsed.product.activation_from_title);
        assert_eq!(parsed.product.offers[0].cents, 750);
    }

    #[test]
    fn validates_rule_shape_selectors_and_json_pointer_escapes() {
        use serde_json::json;
        for rule in [
            json!({"css": "["}),
            json!({"css": ".x", "script": "script", "pointer": "/x"}),
            json!({"css": ".x", "attr": ""}),
            json!({"script": "div", "pointer": "x"}),
            json!({"script": "script", "pointer": "/x~2"}),
            json!({"script": "script", "pointer": "/x", "attr": "content"}),
            json!({"css": format!(".{}", "a".repeat(200))}),
        ] {
            let rules: Rules = serde_json::from_value(json!({"price": rule})).unwrap();
            assert!(!rules.validate());
        }
        let rules: Rules =
            serde_json::from_value(json!({"name": {"script": "script", "pointer": ""}})).unwrap();
        assert!(rules.validate());
        assert!(Rules::default().validate());
    }
}
