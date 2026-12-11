use serde::{Deserialize, Serialize};

#[derive(Clone)]
pub(crate) struct Sample {
    pub link_id: i64,
    pub observed_at: i64,
    /// How long the observation counts ([`crate::offers::Link::fresh_for`] of its link).
    pub fresh_for: i64,
    pub base_cents: Option<i64>,
    pub availability: String,
    pub region: Option<String>,
    pub source: String,
}
#[derive(Clone, Serialize, Deserialize, Debug, PartialEq)]
pub(crate) struct Point {
    pub observed_at: i64,
    pub base_cents: Option<i64>,
    pub link_id: Option<i64>,
    pub region: Option<String>,
    pub source: Option<String>,
    /// End of the validity of the winning observation (FUNC-05: its link's freshness limit); `None` without a price.
    pub fresh_until: Option<i64>,
}
pub(crate) fn minimum_series(samples: &[Sample]) -> Vec<Point> {
    minimum_series_until(samples, None)
}

/// [`minimum_series`] that also follows expiries up to `until` (1.4.0, Preisradar): when the cheapest price runs out after
/// the last observation, a still-fresh dearer one takes over instead of leaving a gap until the next observation.
pub(crate) fn minimum_series_until(samples: &[Sample], until: Option<i64>) -> Vec<Point> {
    use std::collections::{BTreeMap, BTreeSet};
    let Some(last) = samples.iter().map(|s| s.observed_at).max() else {
        return vec![];
    };
    let end = until.map_or(last, |until| until.max(last));
    let mut events: BTreeMap<i64, Vec<&Sample>> = BTreeMap::new();
    for sample in samples {
        events.entry(sample.observed_at).or_default().push(sample);
        let expires = sample.observed_at.saturating_add(sample.fresh_for);
        if expires <= end {
            events.entry(expires).or_default();
        }
    }
    let mut current: BTreeMap<i64, &Sample> = BTreeMap::new();
    let mut output = Vec::new();
    for (time, updates) in events {
        current.retain(|_, s| s.observed_at.saturating_add(s.fresh_for) > time);
        let updated: BTreeSet<_> = updates.iter().map(|s| s.link_id).collect();
        for sample in updates {
            current.remove(&sample.link_id);
            if sample.availability == "in_stock" && sample.base_cents.is_some_and(|n| n > 0) {
                current.insert(sample.link_id, sample);
            }
        }
        let best = current
            .values()
            .min_by_key(|s| (s.base_cents.unwrap_or(i64::MAX), s.link_id));
        let point = Point {
            observed_at: time,
            base_cents: best.and_then(|s| s.base_cents),
            link_id: best.map(|s| s.link_id),
            region: best.and_then(|s| s.region.clone()),
            source: best.map(|s| s.source.clone()),
            fresh_until: best.map(|s| s.observed_at.saturating_add(s.fresh_for)),
        };
        if !updated.is_empty()
            || output.last().is_some_and(|p: &Point| {
                p.link_id != point.link_id || p.base_cents != point.base_cents
            })
        {
            output.push(point);
        }
    }
    output
}

/// A price and the time it held: `(start, end, cents)`, serialized as a three-number array.
pub(crate) type Span = (i64, i64, i64);

/// The time each price of a minimum series was valid (1.4.0, Preisradar), the same rule as the game page's history
/// (`intervals` in history-model.ts): a point holds until the next one, at most until its freshness limit (never less
/// than a day) and never after `now`. Neighbouring spans of the same price are merged, so the list only grows with real
/// changes and gaps, not with every observation.
pub(crate) fn spans(points: &[Point], now: i64) -> Vec<Span> {
    let mut out: Vec<Span> = Vec::new();
    for (i, point) in points.iter().enumerate() {
        let Some(cents) = point.base_cents.filter(|cents| *cents > 0) else {
            continue;
        };
        let next = points.get(i + 1).map_or(i64::MAX, |p| p.observed_at);
        let limit = point
            .fresh_until
            .unwrap_or(0)
            .max(point.observed_at.saturating_add(crate::DAY));
        let end = next.min(limit).min(now);
        if end <= point.observed_at {
            continue;
        }
        match out.last_mut() {
            Some(last) if last.2 == cents && last.1 >= point.observed_at => {
                last.1 = last.1.max(end)
            }
            _ => out.push((point.observed_at, end, cents)),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    fn point(at: i64, cents: Option<i64>, fresh_until: Option<i64>) -> Point {
        Point {
            observed_at: at,
            base_cents: cents,
            link_id: Some(1),
            region: None,
            source: None,
            fresh_until,
        }
    }
    #[test]
    fn spans_merge_equal_neighbours_and_stop_at_freshness_and_now() {
        let day = crate::DAY;
        let points = [
            point(0, Some(1000), Some(2 * day)),
            point(day, Some(1000), Some(3 * day)),
            point(2 * day, Some(900), Some(4 * day)),
            // Expires after a day without a newer observation: a gap until the next price.
            point(10 * day, Some(800), Some(10 * day + 3600)),
            point(20 * day, None, None),
            point(30 * day, Some(700), Some(40 * day)),
        ];
        assert_eq!(
            spans(&points, 35 * day),
            vec![
                (0, 2 * day, 1000),
                (2 * day, 4 * day, 900),
                (10 * day, 11 * day, 800),
                (30 * day, 35 * day, 700),
            ]
        );
        assert!(spans(&[], 0).is_empty());
    }
    #[test]
    fn a_fresh_dearer_price_takes_over_when_the_cheapest_runs_out_after_the_last_observation() {
        let day = crate::DAY;
        let mut cheap = sample(1, 0, Some(2000), "Europe");
        cheap.fresh_for = day;
        let mut dear = sample(2, 0, Some(3000), "Europe");
        dear.fresh_for = 7 * day;
        let samples = [cheap, dear];
        // Without `until` the series ends with the last observation; the cheap price would hold until it runs out.
        assert_eq!(minimum_series(&samples).len(), 1);
        let points = minimum_series_until(&samples, Some(3 * day));
        assert_eq!(
            spans(&points, 3 * day),
            vec![(0, day, 2000), (day, 3 * day, 3000)]
        );
    }
    fn sample(id: i64, time: i64, cents: Option<i64>, region: &str) -> Sample {
        Sample {
            link_id: id,
            observed_at: time,
            fresh_for: crate::pricing::FRESH,
            base_cents: cents,
            region: Some(region.into()),
            source: "eneba".into(),
            availability: if cents.is_some() {
                "in_stock"
            } else {
                "sold_out"
            }
            .into(),
        }
    }
    #[test]
    fn minimum_changes_between_countries_and_retains_the_winning_region() {
        let points = minimum_series(&[
            sample(2, 200, Some(900), "Global"),
            sample(1, 100, Some(1000), "India"),
        ]);
        assert_eq!(
            points
                .iter()
                .map(|p| (p.observed_at, p.base_cents, p.region.as_deref()))
                .collect::<Vec<_>>(),
            vec![
                (100, Some(1000), Some("India")),
                (200, Some(900), Some("Global"))
            ]
        );
    }
    #[test]
    fn simultaneous_quotes_are_one_point_and_withdrawn_or_expired_prices_do_not_win() {
        let points = minimum_series(&[
            sample(1, 100, Some(900), "India"),
            sample(2, 100, Some(1000), "Global"),
            sample(1, 200, None, "India"),
            sample(3, 90000, Some(1200), "Europe"),
        ]);
        assert_eq!(points[0].base_cents, Some(900));
        assert_eq!(points[1].base_cents, Some(1000));
        assert!(
            points
                .iter()
                .any(|p| p.base_cents.is_none() && p.observed_at < 90000)
        );
        assert_eq!(points.last().unwrap().base_cents, Some(1200));
        assert!(minimum_series(&[]).is_empty());
    }
    /// FUNC-05: a price holds for its link's freshness limit, not a fixed day.
    #[test]
    fn a_price_holds_as_long_as_its_link_counts_it_current_func05() {
        let mut weekly = sample(1, 100, Some(900), "Global");
        weekly.fresh_for = 14 * 86400;
        let points = minimum_series(&[weekly, sample(2, 3 * 86400, Some(1000), "Europe")]);
        assert_eq!(
            points
                .iter()
                .map(|p| (p.observed_at, p.base_cents, p.fresh_until))
                .collect::<Vec<_>>(),
            [
                (100, Some(900), Some(100 + 14 * 86400)),
                (3 * 86400, Some(900), Some(100 + 14 * 86400))
            ],
            "three days later the weekly price still wins"
        );
    }
}
