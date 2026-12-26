use super::{
    SearchPage, Shop, ShopError, eneba::sitemap_locs, generic, http::PublicClient, match_key,
    title_key,
};
use scraper::{Html, Selector};
use serde::{Deserialize, Serialize};
use sqlx::{FromRow, SqlitePool};
use std::collections::BTreeSet;
use url::{Host, Url};

pub(super) const HTML_LIMIT: usize = 4 * 1024 * 1024;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, sqlx::Type)]
#[serde(rename_all = "snake_case")]
#[sqlx(rename_all = "snake_case")]
pub(crate) enum Mode {
    #[default]
    Server,
    Browser,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, sqlx::Type)]
#[serde(rename_all = "snake_case")]
#[sqlx(rename_all = "snake_case")]
pub(crate) enum Discovery {
    #[default]
    None,
    Sitemap,
    Search,
}

#[derive(Debug, Serialize, Deserialize)]
pub(crate) struct Config {
    pub name: String,
    pub example_url: String,
    pub mode: Mode,
    #[serde(default)]
    pub browser_user_agent: bool,
    pub link_pattern: String,
    #[serde(default)]
    pub discovery: Discovery,
    pub sitemap_url: Option<String>,
    pub search_url: Option<String>,
    pub purchase_country: String,
    #[serde(default)]
    pub(super) rules: generic::Rules,
}

#[derive(Debug)]
pub(crate) struct CustomShop {
    pub id: String,
    pub host: String,
    pub config: Config,
    pub revision: i64,
}

#[derive(FromRow)]
struct Row {
    id: String,
    host: String,
    name: String,
    example_url: String,
    mode: Mode,
    browser_user_agent: bool,
    link_pattern: String,
    discovery: Discovery,
    sitemap_url: Option<String>,
    search_url: Option<String>,
    purchase_country: String,
    rules: String,
    revision: i64,
}

pub(crate) struct Registry(Vec<CustomShop>);

impl Registry {
    pub(crate) async fn load(pool: &SqlitePool) -> sqlx::Result<Self> {
        Ok(Self(
            sqlx::query_as::<_, Row>("SELECT * FROM custom_shop ORDER BY id")
                .fetch_all(pool)
                .await?
                .into_iter()
                .map(|r| {
                    // Rules this version cannot read (a downgrade, a hand edit) must not take the whole app down:
                    // the shop keeps working with structured data and meta tags.
                    let rules = serde_json::from_str(&r.rules).unwrap_or_else(|_| {
                        tracing::warn!(shop = %r.id, "Ignoring unreadable read rules of a custom shop");
                        generic::Rules::default()
                    });
                    CustomShop {
                        id: r.id,
                        host: r.host,
                        config: Config {
                            name: r.name,
                            example_url: r.example_url,
                            mode: r.mode,
                            browser_user_agent: r.browser_user_agent,
                            link_pattern: r.link_pattern,
                            discovery: r.discovery,
                            sitemap_url: r.sitemap_url,
                            search_url: r.search_url,
                            purchase_country: r.purchase_country,
                            rules,
                        },
                        revision: r.revision,
                    }
                })
                .collect(),
        ))
    }

    pub(crate) fn custom(&self) -> impl Iterator<Item = &CustomShop> {
        self.0.iter()
    }

    pub(crate) fn into_custom(self) -> Vec<CustomShop> {
        self.0
    }

    pub(crate) fn all(&self) -> impl Iterator<Item = Shop<'_>> {
        Shop::ALL.into_iter().chain(self.custom().map(Shop::Custom))
    }

    pub(crate) fn get(&self, id: &str) -> Option<Shop<'_>> {
        Shop::from_id(id).or_else(|| self.custom().find(|shop| shop.id == id).map(Shop::Custom))
    }

    pub(crate) fn product_link(&self, raw: &str) -> Option<(Shop<'_>, Url)> {
        self.all()
            .find_map(|shop| Some((shop, shop.product_url(raw)?)))
    }
}

fn https_url(raw: &str) -> Option<Url> {
    let url = Url::parse(raw).ok()?;
    // The URL crate strips the explicit default port. Check the original authority as well.
    let authority = raw
        .trim()
        .split_once("://")?
        .1
        .split(['/', '?', '#'])
        .next()?;
    let Some(Host::Domain(host)) = url.host() else {
        return None;
    };
    (url.scheme() == "https"
        && !authority.contains([':', '@', '\\'])
        && url.username().is_empty()
        && url.password().is_none()
        && url.fragment().is_none()
        && host.contains('.')
        && !host.ends_with('.')
        && !host.ends_with(".localhost"))
    .then_some(url)
}

pub(crate) fn name_key(name: &str) -> String {
    name.trim().to_lowercase()
}

impl CustomShop {
    pub(crate) fn validate(mut config: Config) -> Result<Self, &'static str> {
        config.name = config.name.trim().to_owned();
        if !(2..=40).contains(&config.name.chars().count())
            || config.name.chars().any(char::is_control)
            || ["eneba", "driffle", "igdb", "xbox", "xbox store"]
                .contains(&name_key(&config.name).as_str())
        {
            return Err("Der Shop-Name muss 2 bis 40 Zeichen haben und eindeutig sein.");
        }
        let example = https_url(&config.example_url)
            .filter(|url| {
                !matches!(
                    url.host_str(),
                    Some(
                        "eneba.com"
                            | "www.eneba.com"
                            | "driffle.com"
                            | "www.driffle.com"
                            | "xbox.com"
                            | "www.xbox.com"
                    )
                )
            })
            .ok_or("Ergänze einen öffentlichen HTTPS-Produktlink zu einem eigenen Shop.")?;
        let pattern = &config.link_pattern;
        if !pattern.starts_with('/')
            || pattern.len() > 200
            || !pattern
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || b"-_./*".contains(&c))
        {
            return Err("Das Produktlink-Muster ist ungültig.");
        }
        if !crate::settings::valid_country(&config.purchase_country) {
            return Err("Wähle ein gültiges Kaufland.");
        }
        if !config.rules.validate() {
            return Err("Mindestens eine Lese-Regel ist ungültig.");
        }
        if config.mode == Mode::Browser {
            config.discovery = Discovery::None;
            config.browser_user_agent = false;
        }
        let mut shop = Self {
            id: String::new(),
            host: example.host_str().unwrap_or_default().into(),
            config,
            revision: 1,
        };
        shop.config.example_url = shop
            .product_url(&shop.config.example_url)
            .ok_or("Der Link passt nicht zum Muster unter „Produktlinks erkennen an“.")?
            .into();
        if shop.config.discovery == Discovery::Sitemap {
            if !shop
                .config
                .sitemap_url
                .as_deref()
                .and_then(|raw| shop.same_host(raw))
                .is_some_and(|url| url.query().is_none())
            {
                return Err("Gib eine HTTPS-Sitemap-Adresse desselben Shops ohne Query an.");
            }
        } else {
            shop.config.sitemap_url = None;
        }
        if shop.config.discovery == Discovery::Search {
            if shop.search_template().is_none() {
                return Err(
                    "Die HTTPS-Suchadresse muss zum Shop gehören und genau einen Parameter mit dem Wert {suche} enthalten.",
                );
            }
        } else {
            shop.config.search_url = None;
        }
        Ok(shop)
    }

    fn same_host(&self, raw: &str) -> Option<Url> {
        let url = https_url(raw)?;
        (url.host_str() == Some(&self.host)).then_some(url)
    }

    /// Recheck a borrowed configuration in the caller's write transaction.
    pub(crate) async fn current_and_enabled(
        &self,
        db: &mut sqlx::SqliteConnection,
    ) -> sqlx::Result<bool> {
        sqlx::query_scalar(
            "SELECT EXISTS(SELECT 1 FROM custom_shop c JOIN source_settings s ON s.id=c.id
            WHERE c.id=? AND c.revision=? AND s.enabled AND s.configured)",
        )
        .bind(&self.id)
        .bind(self.revision)
        .fetch_one(db)
        .await
    }

    pub(crate) fn product_url(&self, raw: &str) -> Option<Url> {
        let mut url = self.same_host(raw)?;
        if url.path().len() > 300 || !path_matches(&self.config.link_pattern, url.path()) {
            return None;
        }
        url.set_query(None);
        Some(url)
    }

    pub(super) fn read(
        &self,
        url: &Url,
        html: &str,
    ) -> Result<generic::Parsed, generic::ReadError> {
        generic::parse(url, html, &self.config.rules, &self.config.purchase_country)
    }

    pub(super) fn searches(&self) -> bool {
        self.config.mode == Mode::Server && self.config.discovery == Discovery::Search
    }

    fn search_template(&self) -> Option<(Url, String)> {
        let raw = self.config.search_url.as_deref()?;
        if raw.matches("{suche}").count() != 1 {
            return None;
        }
        let url = self.same_host(raw)?;
        let mut pairs = url.query_pairs();
        let (key, value) = pairs.next()?;
        if value != "{suche}" || key.is_empty() || pairs.next().is_some() {
            return None;
        }
        let key = key.into_owned();
        Some((url, key))
    }

    pub(super) fn allows_query(&self, url: &Url) -> bool {
        self.searches()
            && self.search_template().is_some_and(|(template, key)| {
                let mut query = url.query_pairs();
                url.path() == template.path()
                    && query.next().is_some_and(|(actual, value)| {
                        actual == key && !value.is_empty() && value.len() <= 300
                    })
                    && query.next().is_none()
            })
    }

    pub(super) async fn search_page(
        &self,
        names: &[String],
        known: &[String],
        page: i64,
    ) -> Result<SearchPage, ShopError> {
        let key = names
            .first()
            .map(|name| title_key(name))
            .filter(|key| !key.is_empty() && key.len() <= 300);
        let mut urls = BTreeSet::new();
        if let (1, Some(title), Some((mut search, parameter))) = (page, key, self.search_template())
        {
            search
                .query_pairs_mut()
                .clear()
                .append_pair(&parameter, &title);
            let mut client = PublicClient::new(Shop::Custom(self)).await?;
            let html = client.get(&search, 2 * 1024 * 1024, false).await?;
            urls.extend(search_links(&html, &search, self, names));
        }
        urls.extend(
            known
                .iter()
                .filter_map(|raw| self.product_url(raw).map(Into::into)),
        );
        Ok(SearchPage {
            urls: urls.into_iter().collect(),
            next_page: None,
        })
    }

    pub(super) async fn discover(
        &self,
        shard: usize,
    ) -> Result<(Vec<(String, String)>, Option<i64>), ShopError> {
        let url = self
            .config
            .sitemap_url
            .as_deref()
            .and_then(|raw| self.same_host(raw))
            .ok_or(ShopError::Parse)?;
        let mut client = PublicClient::new(Shop::Custom(self)).await?;
        let head = client.get(&url, 256 * 1024, true).await?;
        let (body, delay) = if head.contains("<sitemapindex") {
            let index = sitemap_locs(&head)?
                .filter_map(|raw| self.same_host(raw))
                .filter(|url| {
                    url.path().ends_with(".xml")
                        && url.query().is_none()
                        && client.robots_allows(url)
                })
                .take(100)
                .collect::<Vec<_>>();
            let path = index
                .get(shard % index.len().max(1))
                .ok_or(ShopError::Parse)?;
            let delay = (shard < index.len().saturating_sub(1)).then_some(0);
            (client.get(path, 6 * 1024 * 1024, true).await?, delay)
        } else if head.len() == 256 * 1024 {
            (client.get(&url, 6 * 1024 * 1024, true).await?, None)
        } else {
            (head, None)
        };
        let mut seen = BTreeSet::new();
        let candidates = sitemap_locs(&body)?
            .filter_map(|raw| {
                let url = self.product_url(raw)?;
                let key = slug_title(&url);
                (!key.is_empty() && seen.insert(url.to_string())).then(|| (url.into(), key))
            })
            .take(20_000)
            .collect();
        Ok((
            candidates,
            Some(delay.unwrap_or(super::driffle::SITEMAP_EVERY)),
        ))
    }
}

/// Only attach products whose URL or visible link title identifies the searched game.
/// Shop search pages may include recommendations and unrelated products.
fn search_links(html: &str, base: &Url, shop: &CustomShop, names: &[String]) -> BTreeSet<String> {
    let keys: BTreeSet<String> = names.iter().map(|name| match_key(name)).collect();
    let selector = Selector::parse("a[href]").expect("static selector");
    Html::parse_document(html)
        .select(&selector)
        .filter_map(|link| {
            let raw = base.join(link.value().attr("href")?).ok()?;
            let url = shop.product_url(raw.as_str())?;
            let text = link.text().collect::<Vec<_>>().join(" ");
            let title = generic::classify(&text).title;
            (keys.contains(&match_key(&title)) || keys.contains(&match_key(&slug_title(&url))))
                .then(|| url.to_string())
        })
        .take(100)
        .collect()
}

fn slug_title(url: &Url) -> String {
    let slug = url
        .path()
        .trim_end_matches('/')
        .rsplit('/')
        .next()
        .unwrap_or_default();
    generic::classify(&slug.replace(['-', '_'], " ")).title
}

/// Matches a whole bounded URL path, with no backtracking on overlapping stars.
fn path_matches(pattern: &str, path: &str) -> bool {
    let mut matched = vec![false; path.len() + 1];
    matched[0] = true;
    let mut tokens = pattern.bytes().peekable();
    while let Some(token) = tokens.next() {
        if token == b'*' {
            let crosses_segments = tokens.next_if_eq(&b'*').is_some();
            for (i, ch) in path.bytes().enumerate() {
                if crosses_segments || ch != b'/' {
                    matched[i + 1] |= matched[i];
                }
            }
        } else {
            for (i, ch) in path.bytes().enumerate().rev() {
                matched[i + 1] = matched[i] && ch == token;
            }
            matched[0] = false;
        }
    }
    matched[path.len()]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn product_urls_only_accept_matching_https_paths_of_the_same_host() {
        let shop = CustomShop::validate(Config {
            name: "Test-Shop".into(),
            example_url: "https://shop.example/category/demo".into(),
            mode: Mode::Browser,
            browser_user_agent: false,
            link_pattern: "/category/*".into(),
            discovery: Discovery::None,
            sitemap_url: None,
            search_url: None,
            purchase_country: "DE".into(),
            rules: Default::default(),
        })
        .unwrap();
        assert_eq!(
            shop.product_url("https://shop.example/category/demo?utm_medium=test")
                .unwrap()
                .as_str(),
            "https://shop.example/category/demo"
        );
        for raw in [
            "https://other.example/category/demo",
            "https://shop.example:443/category/demo",
            "https://shop.example/category/demo#fragment",
            "https://shop.example/category/one/two",
            "https://127.0.0.1/category/demo",
            "http://shop.example/category/demo",
        ] {
            assert!(shop.product_url(raw).is_none(), "{raw}");
        }
        let results = search_links(
            r#"<a href="/category/recommendation">Other Title Xbox Series X Key</a>
               <a href="/category/42">Sample Game Xbox Series X Key EU</a>
               <a href="/category/sample-game-xbox-one-key-global">View offer</a>"#,
            &Url::parse("https://shop.example/search").unwrap(),
            &shop,
            &["sample game".to_owned()],
        );
        assert_eq!(
            results.into_iter().collect::<Vec<_>>(),
            [
                "https://shop.example/category/42",
                "https://shop.example/category/sample-game-xbox-one-key-global",
            ]
        );
        assert!(path_matches("/category/**", "/category/one/two"));
        assert!(path_matches("/*-i*", "/demo-i123"));
    }
}
