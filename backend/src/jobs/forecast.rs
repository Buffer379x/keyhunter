//! When the waiting jobs will run: the next fetches of the status page and the checks of one game (1.6.3).
//!
//! Each shop's worker is replayed with the claim rules (class order with every fourth job for classes 2 to 5 in turn,
//! retry pause, pacing after each paced job and the daily budget). The result is an estimate: it knows neither how long
//! a fetch takes nor what it finds.

use super::{
    ITEM, JOBS, Kind, PAUSED_AT, REQUEST_WINDOW,
    budget::{daily_limit, pace_gap, period},
    bypass, class, fourth_turn, not_held, queued,
};
use crate::extract::ApiPath;
use crate::{
    ApiResult, DAY, Shared,
    eventlog::GAME_NAME,
    now, offers,
    shops::{Shop, custom::Registry},
};
use axum::{Json, extract::State};
use serde_json::{Value, json};
use sqlx::{AssertSqlSafe, FromRow, SqlitePool};
use std::{
    cmp::Reverse,
    collections::{BTreeMap, BinaryHeap},
};

/// Length of the queue preview of the status page.
pub(super) const UPCOMING: usize = 5;
/// Jobs per shop the preview considers.
const UPCOMING_CANDIDATES: i64 = 200;
/// The checks of a game are replayed this far ahead; a job due later than that is expected at its due time.
const HORIZON: i64 = 3 * DAY;

/// A job of a shop that waits, with what the replay needs.
#[derive(FromRow)]
struct Queued {
    id: i64,
    link_id: Option<i64>,
    wish_id: Option<String>,
    search_page: i64,
    due: i64,
    requested: bool,
    class: i64,
    bypass: bool,
    relevance: i64,
    pace: f64,
    dead_failures: i64,
    /// The item's own; that of a preview's wishes would cost a walk over all of them per job.
    priority: i64,
    preview: bool,
}

impl Queued {
    fn kind(&self) -> Kind {
        Kind::of(self.link_id, self.wish_id.as_deref())
    }
    /// Claim class once a direct user action is done ([`class`]).
    fn class_after(&self) -> usize {
        match self.kind() {
            _ if self.preview => 4,
            Kind::Discovery => 5,
            Kind::Product if self.relevance == 1 => 1,
            Kind::Product => 3,
            Kind::Search => 2,
        }
    }
}

/// Jobs of a shop the scheduler may start: `?1` shop, `?2` now, `?3` now - REQUEST_WINDOW, `?4` paused, `?5` paced
/// until, `?6` limit (-1 none), `?7` latest due time.
pub(super) fn upcoming_sql() -> String {
    format!(
        "SELECT j.id,j.link_id,j.wish_id,j.search_page,j.due,j.requested_at>?3 AS requested,
        {} AS class,{} AS bypass,j.relevance,j.pace,j.dead_failures,COALESCE(t.priority,0) AS priority,COALESCE(t.state,'wished')='preview' AS preview
        FROM shop_job j LEFT JOIN offer_link l ON l.id=j.link_id {ITEM}
        WHERE j.source=?1 AND j.lease_until<=?2 AND j.due<=?7 AND (NOT ?4 OR {}) AND {}
        ORDER BY MAX(j.due,CASE WHEN {} THEN 0 ELSE ?5 END),class,j.due,j.id LIMIT ?6",
        class("?3"),
        bypass("?3"),
        bypass("?3"),
        queued(),
        bypass("?3")
    )
}

/// What a shop's worker reads before each claim.
#[derive(FromRow, Clone, Copy)]
struct Worker {
    paced_until: i64,
    retry_at: i64,
    budget_day: i64,
    jobs_today: i64,
    daily_jobs: Option<i64>,
    poll_interval_seconds: i64,
}

impl Worker {
    /// `None` while the shop is switched off or not set up.
    async fn load(pool: &SqlitePool, shop: Shop<'_>) -> sqlx::Result<Option<Self>> {
        sqlx::query_as(
            "SELECT p.paced_until,p.retry_at,p.budget_day,p.jobs_today,s.daily_jobs,s.poll_interval_seconds
            FROM shop_state p JOIN source_settings s ON s.id=p.source WHERE p.source=? AND s.enabled AND s.configured",
        )
        .bind(shop.id())
        .fetch_optional(pool)
        .await
    }
    fn used(&self, day: i64) -> i64 {
        if self.budget_day == day {
            self.jobs_today
        } else {
            0
        }
    }
    /// Why the shop starts nothing at `t`, and until when.
    fn blocked(&self, t: i64) -> Option<(&'static str, i64)> {
        let day = t / DAY;
        if self.used(day) >= daily_limit(self.daily_jobs) {
            Some(("budget", self.retry_at.max((day + 1) * DAY)))
        } else if self.retry_at > t {
            Some(("retry", self.retry_at))
        } else {
            None
        }
    }
}

/// Due time, id and index of a job; the earliest first.
type Entry = Reverse<(i64, i64, usize)>;

/// The queue of one shop's worker, played forward. The first index of the heaps is [`Queued::bypass`].
struct Replay {
    /// Not due yet.
    future: [BinaryHeap<Entry>; 2],
    /// Due at `clock`, by class.
    ready: [[BinaryHeap<Entry>; 6]; 2],
    clock: i64,
    paced: i64,
    day: i64,
    used: i64,
    limit: i64,
}

impl Replay {
    fn new(worker: &Worker, jobs: &[Queued], t: i64) -> Self {
        let mut replay = Self {
            future: Default::default(),
            ready: Default::default(),
            clock: t.max(worker.retry_at),
            paced: worker.paced_until,
            day: t / DAY,
            used: worker.used(t / DAY),
            limit: daily_limit(worker.daily_jobs),
        };
        for (index, job) in jobs.iter().enumerate() {
            replay.future[usize::from(job.bypass)].push(Reverse((job.due, job.id, index)));
        }
        replay
    }

    /// Start and index of the next job, `None` when none is left. `class` names the class of a job.
    fn next(&mut self, class: impl Fn(usize) -> usize) -> Option<(i64, usize)> {
        let first = |direct: usize| {
            if self.ready[direct].iter().any(|heap| !heap.is_empty()) {
                Some(self.clock)
            } else {
                self.future[direct].peek().map(|Reverse((due, ..))| *due)
            }
        };
        let paced = first(0).map(|at| at.max(self.paced));
        let mut at = [paced, first(1)]
            .into_iter()
            .flatten()
            .min()?
            .max(self.clock);
        if at / DAY != self.day {
            self.day = at / DAY;
            self.used = 0;
        }
        if self.used >= self.limit {
            self.day += 1;
            at = at.max(self.day * DAY);
            self.used = 0;
        }
        for direct in 0..2 {
            while let Some(&Reverse(entry)) = self.future[direct].peek()
                && entry.0 <= at
            {
                self.future[direct].pop();
                self.ready[direct][class(entry.2)].push(Reverse(entry));
            }
        }
        let turn = fourth_turn(self.used).and_then(|turn| usize::try_from(turn).ok());
        let rank = |class: usize| match (class, turn) {
            (0, _) => (0, false),
            (class, Some(turn)) => (1 + usize::from(class < 2), class != turn),
            (class, None) => (class, false),
        };
        let (_, _, direct, class) = (usize::from(self.paced > at)..2)
            .flat_map(|direct| (0..6).map(move |class| (direct, class)))
            .filter_map(|(direct, class)| {
                let Reverse((due, id, _)) = *self.ready[direct][class].peek()?;
                Some((rank(class), (due, id), direct, class))
            })
            .min()?;
        let Reverse((_, _, index)) = self.ready[direct][class].pop()?;
        self.used += 1;
        if direct == 0 {
            self.paced = at + pace_gap(at, self.limit - self.used);
        }
        self.clock = at;
        Some((at, index))
    }
}

async fn load(
    pool: &SqlitePool,
    shop: Shop<'_>,
    worker: &Worker,
    t: i64,
    paused: bool,
    (limit, until): (i64, i64),
) -> sqlx::Result<Vec<Queued>> {
    sqlx::query_as(AssertSqlSafe(upcoming_sql()))
        .bind(shop.id())
        .bind(t)
        .bind(t - REQUEST_WINDOW)
        .bind(paused)
        .bind(worker.paced_until)
        .bind(limit)
        .bind(until)
        .fetch_all(pool)
        .await
}

/// The next [`UPCOMING`] jobs over all active shops, a best estimate (module docs). Running jobs are left out; while the
/// automatic checks are paused only direct user actions remain. `due_at` is the estimated start.
pub(super) async fn upcoming(pool: &SqlitePool, t: i64, paused: bool) -> sqlx::Result<Vec<Value>> {
    let mut picks = Vec::new();
    let registry = Registry::load(pool).await?;
    for shop in registry.all().filter(|shop| shop.is_server()) {
        let Some(worker) = Worker::load(pool, shop).await? else {
            continue;
        };
        let jobs = load(
            pool,
            shop,
            &worker,
            t,
            paused,
            (UPCOMING_CANDIDATES, i64::MAX),
        )
        .await?;
        let mut replay = Replay::new(&worker, &jobs, t);
        let mut starts = Vec::new();
        while starts.len() < UPCOMING
            && let Some(start) = replay.next(|index| jobs[index].class as usize)
        {
            starts.push(start);
        }
        let mut jobs: Vec<_> = jobs.into_iter().map(Some).collect();
        picks.extend(
            starts
                .into_iter()
                .enumerate()
                .filter_map(|(seq, (at, index))| Some((at, seq, shop.id(), jobs[index].take()?))),
        );
    }
    picks.sort_by_key(|(at, seq, _, job)| (*at, *seq, job.class, job.due, job.id));
    picks.truncate(UPCOMING);
    let mut next = Vec::new();
    for (at, _, source, job) in picks {
        let (game, region): (Option<String>, Option<String>) = sqlx::query_as(AssertSqlSafe(format!(
            "SELECT {GAME_NAME},json_extract(l.latest,'$.region') FROM shop_job j LEFT JOIN offer_link l ON l.id=j.link_id {ITEM}
            LEFT JOIN game g ON g.id=t.game_id LEFT JOIN catalog_game c ON c.igdb_id=g.igdb_id WHERE j.id=?"
        )))
        .bind(job.id)
        .fetch_optional(pool)
        .await?
        .unwrap_or_default();
        let kind = job.kind();
        next.push(json!({
            "source": source, "kind": kind.id(), "wish_id": job.wish_id, "link_id": job.link_id,
            "game": game, "region": region,
            "search_page": (kind == Kind::Search).then_some(job.search_page),
            "due_at": at, "requested": job.requested,
        }));
    }
    Ok(next)
}

/// Estimated start of the jobs `wanted` (id and due time) of one shop, by id. A job that has run waits for its interval
/// and comes back, so a shop with more work than budget is not promised too early. Missing: not within [`HORIZON`].
async fn starts(
    pool: &SqlitePool,
    shop: Shop<'_>,
    worker: &Worker,
    t: i64,
    paused: bool,
    wanted: &[(i64, i64)],
) -> sqlx::Result<BTreeMap<i64, i64>> {
    let until = t + HORIZON;
    let mut found: BTreeMap<i64, i64> = wanted
        .iter()
        .filter(|(_, due)| *due > until)
        .copied()
        .collect();
    if found.len() == wanted.len() {
        return Ok(found);
    }
    let jobs = load(pool, shop, worker, t, paused, (-1, until)).await?;
    let mut replay = Replay::new(worker, &jobs, t);
    let mut done = vec![false; jobs.len()];
    while found.len() < wanted.len()
        && let Some((at, index)) = replay.next(|index| {
            if done[index] {
                jobs[index].class_after()
            } else {
                jobs[index].class as usize
            }
        })
        && at <= until
    {
        let job = &jobs[index];
        done[index] = true;
        if wanted.iter().any(|(id, _)| *id == job.id) {
            found.entry(job.id).or_insert(at);
        }
        let wait = period(
            shop,
            job.kind(),
            worker.poll_interval_seconds,
            job.preview,
            job.pace,
            job.dead_failures,
            job.priority,
        );
        replay.future[0].push(Reverse((at + wait, job.id, index)));
    }
    Ok(found)
}

/// A job of one game as the page shows it.
#[derive(FromRow)]
struct Check {
    id: i64,
    source: String,
    link_id: Option<i64>,
    region: Option<String>,
    due: i64,
    checked_at: Option<i64>,
    last_error: Option<String>,
    running: bool,
    requested: bool,
    enabled: bool,
    held: bool,
    queued: bool,
    bypass: bool,
}

/// The jobs of an item: `?1` item, `?2` now, `?5` now - REQUEST_WINDOW. Rejected products are never checked.
fn checks_sql() -> String {
    format!(
        "SELECT j.id,j.source,j.link_id,json_extract(l.latest,'$.region') AS region,j.due,COALESCE(j.checked_at,l.attempted_at) AS checked_at,
        j.last_error,j.lease_until>?2 AS running,j.requested_at>?5 AS requested,(s.enabled AND s.configured) AS enabled,
        NOT {} AS held,({}) AS queued,{} AS bypass
        FROM {JOBS} WHERE t.id=?1 AND (j.link_id IS NULL OR l.review!='rejected') ORDER BY j.id",
        not_held(),
        queued(),
        bypass("?5")
    )
}

/// The checks of one item in the order they are expected: running, then by estimated start, then those that wait for
/// more than [`HORIZON`] or are held. Shops read only in the owner's browser have none.
pub(super) async fn checks(pool: &SqlitePool, id: &str, t: i64) -> sqlx::Result<Vec<Value>> {
    let paused: bool = sqlx::query_scalar(AssertSqlSafe(format!("SELECT {PAUSED_AT} IS NOT NULL")))
        .fetch_one(pool)
        .await?;
    let rows: Vec<Check> = offers::clock(
        sqlx::query_as(AssertSqlSafe(checks_sql())).bind(id.to_owned()),
        t,
    )
    .fetch_all(pool)
    .await?;
    let registry = Registry::load(pool).await?;
    let mut by_shop = BTreeMap::<String, Vec<Check>>::new();
    for row in rows {
        by_shop.entry(row.source.clone()).or_default().push(row);
    }
    let mut found = Vec::new();
    for (source, rows) in by_shop {
        let Some(shop) = registry.get(&source).filter(|shop| shop.is_server()) else {
            continue;
        };
        // Why a job does not run at all: its shop is off, its game is paused, everything is paused, or it rests (the
        // preview of an edition nobody looks at).
        let hold = |row: &Check| {
            if row.running {
                None
            } else if !row.enabled {
                Some("shop")
            } else if row.held {
                Some("wish")
            } else if !row.queued {
                Some("rest")
            } else if paused && !row.bypass {
                Some("all")
            } else {
                None
            }
        };
        let wanted: Vec<(i64, i64)> = rows
            .iter()
            .filter(|row| !row.running && hold(row).is_none())
            .map(|row| (row.id, row.due))
            .collect();
        let worker = Worker::load(pool, shop).await?;
        let starts = match &worker {
            Some(worker) if !wanted.is_empty() => {
                starts(pool, shop, worker, t, paused, &wanted).await?
            }
            _ => BTreeMap::new(),
        };
        let blocked = worker.and_then(|worker| worker.blocked(t));
        for row in rows {
            let hold = hold(&row);
            let at = starts.get(&row.id).copied();
            let waits = blocked
                .filter(|(_, until)| !row.running && hold.is_none() && row.due < *until)
                .map(|(reason, _)| reason);
            found.push((
                (!row.running, at.is_none(), at, hold.is_some()),
                json!({
                    "id": row.id, "source": source, "name": shop.name(),
                    "kind": Kind::of(row.link_id, Some(id)).id(), "link_id": row.link_id, "region": row.region,
                    "at": at, "running": row.running, "requested": row.requested, "hold": hold, "waits": waits,
                    "checked_at": row.checked_at, "last_error": row.last_error,
                }),
            ));
        }
    }
    found.sort_by_key(|(order, _)| *order);
    Ok(found.into_iter().map(|(_, check)| check).collect())
}

/// GET /api/v1/wishlist/{id}/checks: when the shops are asked about this game next, one entry per product and search.
/// `at` is the estimated start, null for a running or held check and for one not expected within three days.
pub(crate) async fn list(
    State(state): State<Shared>,
    ApiPath(id): ApiPath<String>,
) -> ApiResult<Json<Value>> {
    offers::wish(&state.pool, &id).await?;
    let t = now();
    Ok(Json(
        json!({"now": t, "checks": checks(&state.pool, &id, t).await?}),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::jobs::{tests::*, *};

    fn links_and_starts(next: &[Value]) -> Vec<(i64, i64)> {
        next.iter()
            .map(|e| {
                (
                    e["link_id"].as_i64().unwrap(),
                    e["due_at"].as_i64().unwrap(),
                )
            })
            .collect()
    }

    #[tokio::test]
    async fn upcoming_jobs_follow_the_claim_order_and_the_pace() {
        let pool = empty_queue().await;
        let t = now();
        let old = add_link(&pool, "w", 0, t - 10).await;
        let future = add_link(&pool, "w", 1, t + 3600).await;
        let requested = add_link(&pool, "w", 2, t - 5).await;
        sqlx::query("UPDATE shop_job SET requested_at=? WHERE link_id=?")
            .bind(t)
            .bind(requested)
            .execute(&pool)
            .await
            .unwrap();
        let next = upcoming(&pool, t, false).await.unwrap();
        // The requested refresh (class 0) goes before the older due job; the future job waits for its time.
        assert_eq!(
            links_and_starts(&next),
            [(requested, t), (old, t), (future, t + 3600)]
        );
        assert_eq!(next[0]["requested"], true);
        assert_eq!(next[1]["requested"], false);
        assert_eq!(next[0]["game"], "w");
        assert_eq!(next[0]["kind"], "product");
        assert_eq!(next[0]["source"], "eneba");
        assert!(next[0]["search_page"].is_null());
        // Five at most; paced jobs follow each other at the pace gap, the requested one does not count.
        for n in 3..10 {
            add_link(&pool, "w", n, t - 100).await;
        }
        let next = upcoming(&pool, t, false).await.unwrap();
        assert_eq!(next.len(), 5);
        assert_eq!(next[0]["link_id"], requested);
        let limit = daily_limit(None);
        let second = t + pace_gap(t, limit - 2);
        assert_eq!(next[1]["due_at"], t);
        assert_eq!(next[2]["due_at"], second);
        assert_eq!(next[3]["due_at"], second + pace_gap(second, limit - 3));
    }

    #[tokio::test]
    async fn upcoming_jobs_leave_out_owned_rejected_running_and_switched_off_shops() {
        let pool = empty_queue().await;
        let t = now();
        add_item(&pool, "owned", "owned").await;
        let kept = add_link(&pool, "w", 0, t - 10).await;
        add_link(&pool, "owned", 1, t - 10).await;
        let rejected = add_link(&pool, "w", 2, t - 10).await;
        sqlx::query("UPDATE offer_link SET review='rejected' WHERE id=?")
            .bind(rejected)
            .execute(&pool)
            .await
            .unwrap();
        let running = add_link(&pool, "w", 3, t - 10).await;
        sqlx::query("UPDATE shop_job SET lease_until=? WHERE link_id=?")
            .bind(t + 60)
            .bind(running)
            .execute(&pool)
            .await
            .unwrap();
        // Driffle is switched off in a fresh database.
        let off: i64 = sqlx::query_scalar("INSERT INTO offer_link(wish_id,source,url) VALUES('w','driffle','https://driffle.com/de/x-xbox-live-digital-key-p1') RETURNING id")
            .fetch_one(&pool)
            .await
            .unwrap();
        sqlx::query("INSERT INTO shop_job(source,link_id,due) VALUES('driffle',?,?)")
            .bind(off)
            .bind(t - 10)
            .execute(&pool)
            .await
            .unwrap();
        let next = upcoming(&pool, t, false).await.unwrap();
        assert_eq!(links_and_starts(&next), [(kept, t)]);
        // Paused: only direct user actions remain.
        assert!(upcoming(&pool, t, true).await.unwrap().is_empty());
        sqlx::query("UPDATE shop_job SET requested_at=? WHERE link_id=?")
            .bind(t)
            .bind(kept)
            .execute(&pool)
            .await
            .unwrap();
        let next = upcoming(&pool, t, true).await.unwrap();
        assert_eq!(links_and_starts(&next), [(kept, t)]);
        assert_eq!(next[0]["requested"], true);
    }

    async fn set(pool: &SqlitePool, sql: &str) {
        sqlx::raw_sql(AssertSqlSafe(sql.to_owned()))
            .execute(pool)
            .await
            .unwrap();
    }
    fn starts_of(checks: &[Value]) -> Vec<(i64, Option<i64>)> {
        checks
            .iter()
            .map(|c| (c["link_id"].as_i64().unwrap(), c["at"].as_i64()))
            .collect()
    }

    /// The estimate of a game's checks is what the worker does: the same jobs claimed at the same times, with other
    /// games in between, jobs that come back after their interval, every fourth job of the other classes and midnight.
    #[tokio::test]
    async fn the_checks_of_a_game_are_expected_when_the_worker_starts_them() {
        const T0: i64 = 1_800_000_000 - 1_800_000_000 % DAY + 23 * 3600;
        let pool = empty_queue().await;
        add_item(&pool, "other", "wished").await;
        for n in 0..12 {
            let link = add_link(&pool, "other", n, T0 - 500 + n as i64).await;
            set(
                &pool,
                &format!(
                    "UPDATE shop_job SET relevance={},pace=0.5 WHERE link_id={link}",
                    1 + n % 2
                ),
            )
            .await;
        }
        let mine = [
            add_link(&pool, "w", 20, T0 - 100).await,
            add_link(&pool, "w", 21, T0 + 700).await,
            add_link(&pool, "w", 22, T0 + 9000).await,
        ];
        set(
            &pool,
            &format!(
                "UPDATE shop_job SET relevance=2 WHERE link_id={};
            UPDATE source_settings SET daily_jobs=60,poll_interval_seconds=900 WHERE id='eneba';
            UPDATE shop_state SET budget_day={},jobs_today=40 WHERE source='eneba'",
                mine[1],
                T0 / DAY
            ),
        )
        .await;
        let expected = starts_of(&checks(&pool, "w", T0).await.unwrap());
        let mut seen = Vec::new();
        let mut t = T0;
        while seen.len() < mine.len() {
            if let Some(job) = claim(&pool, Shop::Eneba, "aa", t, 500).await.unwrap() {
                let link = job.link_id.unwrap();
                if mine.contains(&link) && seen.iter().all(|(known, _)| *known != link) {
                    seen.push((link, Some(t)));
                }
                // Done at once, due again after its interval (at least 15 minutes).
                set(
                    &pool,
                    &format!(
                        "UPDATE shop_job SET lease_until=0,lease_token=NULL,due={} WHERE id={}",
                        t + 900,
                        job.id
                    ),
                )
                .await;
            }
            t += 1;
            assert!(t < T0 + DAY, "{seen:?} of {expected:?}");
        }
        assert_eq!(expected, seen);
        assert!(
            expected.iter().any(|(_, at)| at.unwrap() / DAY > T0 / DAY),
            "{expected:?}"
        );
    }

    #[tokio::test]
    async fn a_check_tells_what_holds_it() {
        let pool = empty_queue().await;
        let t = now();
        let link = add_link(&pool, "w", 0, t - 10).await;
        let far = add_link(&pool, "w", 1, t + 20 * DAY).await;
        let rejected = add_link(&pool, "w", 2, t).await;
        set(
            &pool,
            &format!("UPDATE offer_link SET review='rejected' WHERE id={rejected}"),
        )
        .await;
        let state = async || {
            let found = checks(&pool, "w", t).await.unwrap();
            let check = found.iter().find(|c| c["link_id"] == link).unwrap();
            (
                found.len(),
                check["at"].as_i64(),
                check["hold"].clone(),
                check["waits"].clone(),
            )
        };
        let free = (Value::Null, Value::Null);
        assert_eq!(state().await, (2, Some(t), free.0.clone(), free.1));
        assert_eq!(
            starts_of(&checks(&pool, "w", t).await.unwrap()),
            [(link, Some(t)), (far, Some(t + 20 * DAY))],
            "beyond the horizon the due time counts"
        );
        // The shop pauses after an error, then its budget is used up.
        set(
            &pool,
            &format!(
                "UPDATE shop_state SET retry_at={} WHERE source='eneba'",
                t + 700
            ),
        )
        .await;
        assert_eq!(
            state().await,
            (2, Some(t + 700), Value::Null, json!("retry"))
        );
        set(&pool, &format!(
            "UPDATE shop_state SET retry_at=0,budget_day={},jobs_today=100000 WHERE source='eneba'",
            t / DAY
        ))
        .await;
        assert_eq!(
            state().await,
            (2, Some((t / DAY + 1) * DAY), Value::Null, json!("budget"))
        );
        set(
            &pool,
            "UPDATE shop_state SET jobs_today=0 WHERE source='eneba'",
        )
        .await;
        // Paused: everything, or the game; a check the owner asked for runs all the same.
        for (pause, hold) in [
            (
                format!("UPDATE app_settings SET fetch_paused_at={t}"),
                "all",
            ),
            (
                format!("UPDATE wishlist_item SET paused_at={t} WHERE id='w'"),
                "wish",
            ),
        ] {
            set(&pool, &pause).await;
            assert_eq!(state().await, (2, None, json!(hold), Value::Null));
        }
        set(
            &pool,
            &format!("UPDATE shop_job SET requested_at={t} WHERE link_id={link}"),
        )
        .await;
        assert_eq!(state().await, (2, Some(t), Value::Null, Value::Null));
        set(
            &pool,
            &format!(
                "UPDATE shop_job SET lease_until={} WHERE link_id={link}",
                t + 60
            ),
        )
        .await;
        let found = checks(&pool, "w", t).await.unwrap();
        assert_eq!(
            (&found[0]["running"], &found[0]["at"]),
            (&json!(true), &Value::Null)
        );
        set(&pool, "UPDATE shop_job SET lease_until=0; UPDATE source_settings SET enabled=0 WHERE id='eneba'").await;
        assert_eq!(state().await, (2, None, json!("shop"), Value::Null));
    }

    /// The estimate of one game replays the whole queue of its shops; it stays fast on a large wishlist.
    #[tokio::test]
    async fn the_checks_of_a_game_stay_fast_at_500_wishes() {
        const T0: i64 = 1_800_000_000 - 1_800_000_000 % DAY + 12 * 3600;
        let pool = large_queue(T0).await;
        for alias in ["any_wish"] {
            assert_evaluated_once(&pool, &checks_sql(), alias).await;
        }
        let us = median_us(5, || {
            let pool = pool.clone();
            async move {
                assert!(!checks(&pool, "w1", T0).await.unwrap().is_empty());
            }
        })
        .await;
        println!("Checks of a game at 500 wishes: median {us} µs");
        assert!(us < 400_000, "checks took {us} µs");
    }
}
