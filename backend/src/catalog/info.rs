//! Facts about a game for the tab "Info" (1.6.0): ratings, genres, companies, age ratings and links. Only the detail
//! query of one game asks for them ([`FIELDS`]); search and edition answers stay small and never carry them.
use crate::now;
use serde::{Deserialize, Serialize};

/// Fields on top of the base fields, for the query of a single game.
pub(super) const FIELDS: &str = "rating,rating_count,aggregated_rating,aggregated_rating_count,genres.name,themes.name,game_modes.name,involved_companies.company.name,involved_companies.developer,involved_companies.publisher,age_ratings.organization.name,age_ratings.rating_category.rating,collections.name,franchises.name,websites.type.type";

/// Longest list and text kept of an answer.
const LIST: usize = 12;
const TEXT: usize = 120;

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct GameInfo {
    /// Rounded mean of 100 with the number of ratings; `critics` from external reviews, `users` from IGDB members.
    pub critics: Option<Score>,
    pub users: Option<Score>,
    pub genres: Vec<String>,
    pub themes: Vec<String>,
    pub modes: Vec<String>,
    pub developers: Vec<String>,
    pub publishers: Vec<String>,
    /// USK and PEGI only, e.g. "USK 16".
    pub age_ratings: Vec<String>,
    pub series: Vec<String>,
    pub links: Vec<Link>,
    pub fetched_at: i64,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Score {
    pub score: i64,
    pub count: i64,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Link {
    /// The kind IGDB gives the link ("Official Website"); the browser words it.
    pub kind: String,
    pub url: String,
}

/// The extra part of a raw answer; every field may be missing.
#[derive(Deserialize, Default)]
pub(super) struct Raw {
    rating: Option<f64>,
    rating_count: Option<i64>,
    aggregated_rating: Option<f64>,
    aggregated_rating_count: Option<i64>,
    #[serde(default)]
    genres: Vec<Named>,
    #[serde(default)]
    themes: Vec<Named>,
    #[serde(default)]
    game_modes: Vec<Named>,
    #[serde(default)]
    involved_companies: Vec<Company>,
    #[serde(default)]
    age_ratings: Vec<Age>,
    #[serde(default)]
    collections: Vec<Named>,
    #[serde(default)]
    franchises: Vec<Named>,
}
#[derive(Deserialize)]
struct Named {
    name: Option<String>,
}
#[derive(Deserialize)]
struct Company {
    company: Option<Named>,
    #[serde(default)]
    developer: bool,
    #[serde(default)]
    publisher: bool,
}
#[derive(Deserialize)]
struct Age {
    organization: Option<Named>,
    rating_category: Option<AgeCategory>,
}
#[derive(Deserialize)]
struct AgeCategory {
    rating: Option<String>,
}

/// Trimmed, non-empty, short names, each once, in the given order.
fn names(all: impl IntoIterator<Item = Option<String>>) -> Vec<String> {
    let mut out: Vec<String> = vec![];
    for name in all.into_iter().flatten() {
        let name: String = name.trim().chars().take(TEXT).collect();
        if !name.is_empty() && !out.contains(&name) && out.len() < LIST {
            out.push(name);
        }
    }
    out
}

/// A score needs its count: a mean without ratings says nothing.
fn score(mean: Option<f64>, count: Option<i64>) -> Option<Score> {
    let (mean, count) = mean.zip(count)?;
    ((0.0..=100.0).contains(&mean) && count > 0).then(|| Score {
        score: mean.round() as i64,
        count,
    })
}

/// "USK 16" or "PEGI 16" of the label IGDB gives ("16", "Sixteen", "USK_16"); other boards and unknown labels are left out.
fn age(raw: Age) -> Option<String> {
    let board = raw.organization?.name?.trim().to_ascii_uppercase();
    if board != "USK" && board != "PEGI" {
        return None;
    }
    let label = raw.rating_category?.rating?.trim().to_ascii_lowercase();
    let label = label
        .strip_prefix(&board.to_ascii_lowercase())
        .unwrap_or(&label)
        .trim_matches([' ', '_', '-', '+']);
    let years = match label {
        "three" => 3,
        "seven" => 7,
        "twelve" => 12,
        "sixteen" => 16,
        "eighteen" => 18,
        digits => digits.parse::<u8>().ok()?,
    };
    let known: &[u8] = if board == "USK" {
        &[0, 6, 12, 16, 18]
    } else {
        &[3, 7, 12, 16, 18]
    };
    known.contains(&years).then(|| format!("{board} {years}"))
}

/// A web address the browser may open: http(s) with a host, no user part.
fn web(url: &str) -> bool {
    url.len() <= 500
        && reqwest::Url::parse(url).is_ok_and(|url| {
            matches!(url.scheme(), "http" | "https")
                && url.host_str().is_some_and(|host| host.contains('.'))
                && url.username().is_empty()
                && url.password().is_none()
        })
}

impl Raw {
    pub(super) fn info(
        self,
        links: impl IntoIterator<Item = (Option<String>, String)>,
    ) -> GameInfo {
        let (developers, publishers) = (
            names(
                self.involved_companies
                    .iter()
                    .filter(|c| c.developer)
                    .map(company),
            ),
            names(
                self.involved_companies
                    .iter()
                    .filter(|c| c.publisher)
                    .map(company),
            ),
        );
        // USK first: the German board.
        let mut age_ratings = names(self.age_ratings.into_iter().map(age));
        age_ratings.sort_by_key(|rating| !rating.starts_with("USK"));
        GameInfo {
            critics: score(self.aggregated_rating, self.aggregated_rating_count),
            users: score(self.rating, self.rating_count),
            genres: names(self.genres.into_iter().map(|n| n.name)),
            themes: names(self.themes.into_iter().map(|n| n.name)),
            modes: names(self.game_modes.into_iter().map(|n| n.name)),
            developers,
            publishers,
            age_ratings,
            series: names(
                self.collections
                    .into_iter()
                    .chain(self.franchises)
                    .map(|n| n.name),
            ),
            links: links
                .into_iter()
                .filter(|(_, url)| web(url))
                .filter_map(|(kind, url)| {
                    Some(Link {
                        kind: names([kind]).pop()?,
                        url,
                    })
                })
                .take(LIST)
                .collect(),
            fetched_at: now(),
        }
    }
}
fn company(company: &Company) -> Option<String> {
    company.company.as_ref()?.name.clone()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_full_answer_keeps_the_facts() {
        let raw: Raw = serde_json::from_value(json!({
            "rating":80.6,"rating_count":1204,"aggregated_rating":85.2,"aggregated_rating_count":42,
            "genres":[{"id":1,"name":"Adventure"},{"id":1,"name":"Adventure"},{"id":2}],
            "themes":[{"id":1,"name":"Science fiction"}],"game_modes":[{"id":1,"name":"Single player"}],
            "involved_companies":[
                {"id":1,"company":{"id":1,"name":"Studio"},"developer":true,"publisher":false},
                {"id":2,"company":{"id":2,"name":"Publisher"},"developer":false,"publisher":true},
                {"id":3,"company":{"id":3,"name":"Porting"},"developer":false,"publisher":false}],
            "age_ratings":[
                {"id":1,"organization":{"id":1,"name":"ESRB"},"rating_category":{"id":1,"rating":"T"}},
                {"id":2,"organization":{"id":2,"name":"PEGI"},"rating_category":{"id":2,"rating":"16"}},
                {"id":3,"organization":{"id":4,"name":"USK"},"rating_category":{"id":3,"rating":"USK_16"}}],
            "collections":[{"id":1,"name":"Series"}],"franchises":[{"id":1,"name":"Series"},{"id":2,"name":"Universe"}]
        }))
        .unwrap();
        let info = raw.info([
            (
                Some("Official Website".into()),
                "https://game.example/".into(),
            ),
            (
                Some("Official Website".into()),
                "javascript:alert(1)".into(),
            ),
            (
                Some("Wikipedia".into()),
                "https://user:pw@wiki.example/".into(),
            ),
            (None, "https://nowhere.example/".into()),
        ]);
        assert_eq!(
            info.critics,
            Some(Score {
                score: 85,
                count: 42
            })
        );
        assert_eq!(
            info.users,
            Some(Score {
                score: 81,
                count: 1204
            })
        );
        assert_eq!(info.genres, ["Adventure"]);
        assert_eq!(
            (info.developers, info.publishers),
            (vec!["Studio".to_string()], vec!["Publisher".to_string()])
        );
        assert_eq!(info.age_ratings, ["USK 16", "PEGI 16"]);
        assert_eq!(info.series, ["Series", "Universe"]);
        assert_eq!(
            info.links.len(),
            1,
            "only named http(s) links without a user part"
        );
    }

    #[test]
    fn a_sparse_answer_invents_nothing() {
        let raw: Raw = serde_json::from_value(json!({"rating":70.0,"age_ratings":[
            {"id":1,"organization":{"id":2,"name":"PEGI"},"rating_category":{"id":1,"rating":"RP"}},
            {"id":2,"organization":{"id":4,"name":"USK"}}]}))
        .unwrap();
        let info = raw.info([]);
        assert_eq!(
            GameInfo {
                fetched_at: 0,
                ..info
            },
            GameInfo::default(),
            "a mean without a count is left out too"
        );
    }

    #[test]
    fn age_labels() {
        for (board, label, expected) in [
            ("PEGI", "Three", Some("PEGI 3")),
            ("PEGI", "Eighteen", Some("PEGI 18")),
            ("USK", "0", Some("USK 0")),
            ("USK", "7", None),
            ("CERO", "18", None),
        ] {
            let raw = serde_json::from_value(
                json!({"organization":{"name":board},"rating_category":{"rating":label}}),
            )
            .unwrap();
            assert_eq!(age(raw).as_deref(), expected, "{board} {label}");
        }
    }
}
