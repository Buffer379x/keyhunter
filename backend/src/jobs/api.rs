//! The fetch status page: queue, budget, pauses, history and the jobs that come next.

use super::{
    ITEM, JOBS, PAUSED_AT, REQUEST_WINDOW, RUN_RETENTION,
    budget::{daily_budget, daily_limit, default_budget, demand, pace_gap},
    bypass,
    forecast::upcoming,
    queued, waiting,
};
use crate::extract::ApiJson;
use crate::{
    ApiResult, DAY, Shared,
    eventlog::{self, Area, Level},
    now,
    shops::Shop,
};
use axum::{
    Json,
    extract::{Query, State, rejection::QueryRejection},
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sqlx::{AssertSqlSafe, FromRow, SqlitePool};
use std::collections::BTreeMap;

/// Budget part of the fetch status of one shop.
pub(super) async fn budget_status(
    pool: &SqlitePool,
    shop: Shop<'_>,
    t: i64,
) -> sqlx::Result<Value> {
    let today = t - t.rem_euclid(DAY);
    let (setting, used, paced_until, retry_at, enabled): (Option<i64>, i64, i64, i64, bool) =
        sqlx::query_as(
            "SELECT s.daily_jobs,CASE WHEN p.budget_day=? THEN p.jobs_today ELSE 0 END,p.paced_until,p.retry_at,(s.enabled AND s.configured)
            FROM shop_state p JOIN source_settings s ON s.id=p.source WHERE p.source=?",
        )
        .bind(t / DAY)
        .bind(shop.id())
        .fetch_one(pool)
        .await?;
    let limit = daily_limit(setting);
    let limit_source = if setting.is_some() {
        "setting"
    } else {
        default_budget().1
    };
    // A paced job waits for `paced_until`, a direct user action only for its due time.
    let next_job: Option<i64> = sqlx::query_scalar(AssertSqlSafe(format!(
        "SELECT MIN(CASE WHEN {} THEN j.due ELSE MAX(j.due,?4) END)
        FROM shop_job j LEFT JOIN offer_link l ON l.id=j.link_id {ITEM} WHERE j.source=?1 AND {}",
        bypass("?3"),
        queued()
    )))
    .bind(shop.id())
    .bind(t)
    .bind(t - REQUEST_WINDOW)
    .bind(paced_until)
    .fetch_one(pool)
    .await?;
    let paused: bool = sqlx::query_scalar(AssertSqlSafe(format!("SELECT {PAUSED_AT} IS NOT NULL")))
        .fetch_one(pool)
        .await?;
    let next_at = next_job.filter(|_| enabled && !paused).map(|at| {
        let at = at.max(t).max(retry_at);
        if used >= limit {
            at.max(today + DAY)
        } else {
            at
        }
    });
    let hours: Vec<(i64, i64)> = sqlx::query_as(
        "SELECT (started_at-?2)/3600,COUNT(*) FROM job_run WHERE source=?1 AND via IS NULL AND started_at>=?2 AND started_at<?2+86400 GROUP BY 1",
    )
    .bind(shop.id())
    .bind(today)
    .fetch_all(pool)
    .await?;
    let mut by_hour = [0i64; 24];
    for (hour, count) in hours {
        if let Some(slot) = usize::try_from(hour).ok().and_then(|h| by_hour.get_mut(h)) {
            *slot = count;
        }
    }
    Ok(json!({
        "used": used,
        "limit": limit,
        "limit_source": limit_source,
        "demand_per_day": demand(pool, shop, t).await?.round() as i64,
        "pace_seconds": pace_gap(t, limit - used),
        "next_at": next_at,
        "by_hour": by_hour,
    }))
}

/// POST /api/v1/status/fetch/pause `{"paused": bool}`: pause or resume the automatic shop checks.
/// While paused only direct user actions run (requested refresh, first search of a new wish).
pub(crate) async fn set_paused(
    State(state): State<Shared>,
    ApiJson(input): ApiJson<Value>,
) -> ApiResult<Json<Value>> {
    let Some(paused) = input["paused"].as_bool() else {
        return Err(crate::ApiError(
            axum::http::StatusCode::BAD_REQUEST,
            "Ungültige Anfrage.",
        ));
    };
    // Pausing again keeps the original start; resuming clears it.
    sqlx::query("UPDATE app_settings SET fetch_paused_at=CASE WHEN ? THEN COALESCE(fetch_paused_at,?) END WHERE id=1")
        .bind(paused)
        .bind(now())
        .execute(&state.pool)
        .await?;
    let paused_at: Option<i64> = sqlx::query_scalar(AssertSqlSafe(format!("SELECT {PAUSED_AT}")))
        .fetch_one(&state.pool)
        .await?;
    let message = if paused {
        "Automatische Abfragen pausiert"
    } else {
        "Automatische Abfragen fortgesetzt"
    };
    eventlog::record(&state.pool, Level::Info, Area::Settings, message).await;
    Ok(Json(json!({ "paused_at": paused_at })))
}

/// Due jobs of a shop that really wait ([`waiting`]): count, oldest due time, requested refreshes, products, searches.
pub(super) async fn backlog(
    pool: &SqlitePool,
    shop: Shop<'_>,
    t: i64,
) -> sqlx::Result<(i64, Option<i64>, i64, i64, i64)> {
    sqlx::query_as(AssertSqlSafe(format!(
        "SELECT COUNT(*),MIN(j.due),COALESCE(SUM(j.requested_at>?5),0),COALESCE(SUM(j.link_id IS NOT NULL),0),
        COALESCE(SUM(j.wish_id IS NOT NULL),0) FROM {JOBS} WHERE j.source=?1 AND {}",
        waiting()
    )))
    .bind(shop.id())
    .bind(t)
    .bind(t / DAY)
    .bind(daily_budget())
    .bind(t - REQUEST_WINDOW)
    .fetch_one(pool)
    .await
}

/// This many products in a row without a readable price make a shop suspicious (1.6.1).
const UNREADABLE_FROM: i64 = 3;

/// Shops that answer, but whose pages give no readable price any more (1.6.1): usually the shop changed its page format.
/// Counted are the products read since the last readable price of the shop that had a price before: a single product
/// between readable ones never warns, a sold-out one says nothing either way. Ends with the first readable price.
async fn unreadable(pool: &SqlitePool, t: i64) -> sqlx::Result<BTreeMap<String, Value>> {
    // A product with a price in its history, and not set aside.
    const PRICED: &str = "l.review!='rejected' AND EXISTS(SELECT 1 FROM price_observation o WHERE o.link_id=l.id AND o.stock_cents IS NOT NULL)";
    let rows: Vec<(String, i64)> = sqlx::query_as(AssertSqlSafe(format!(
        "WITH run AS (SELECT id,source,link_id,outcome,detail FROM job_run WHERE kind='product' AND via IS NULL AND started_at>=?),
        last AS (SELECT source,MAX(id) AS id FROM run WHERE outcome='ok' AND detail LIKE '% ct' GROUP BY source)
        SELECT r.source,COUNT(DISTINCT r.link_id) FROM run r JOIN offer_link l ON l.id=r.link_id LEFT JOIN last ON last.source=r.source
        WHERE r.id>COALESCE(last.id,0) AND (r.outcome='invalid_response' OR (r.outcome='ok' AND r.detail='unknown')) AND {PRICED}
        GROUP BY r.source HAVING COUNT(DISTINCT r.link_id)>1"
    )))
    .bind(t - RUN_RETENTION)
    .fetch_all(pool)
    .await?;
    let mut found = BTreeMap::new();
    for (source, affected) in rows {
        let (products, since): (i64, Option<i64>) = sqlx::query_as(AssertSqlSafe(format!(
            "SELECT COUNT(*),MAX((SELECT MAX(o.observed_at) FROM price_observation o WHERE o.link_id=l.id AND o.stock_cents IS NOT NULL))
            FROM offer_link l WHERE l.source=? AND {PRICED}"
        )))
        .bind(&source)
        .fetch_one(pool)
        .await?;
        if affected >= UNREADABLE_FROM.min(products) {
            found.insert(
                source,
                json!({"affected": affected, "products": products, "since": since}),
            );
        }
    }
    Ok(found)
}

/// GET /api/v1/status/fetch: queue, budget, pauses and recent runs per shop.
pub(crate) async fn status(State(state): State<Shared>) -> ApiResult<Json<Value>> {
    let t = now();
    type ShopRow = (String, bool, Option<i64>, Option<String>, i64);
    let rows: Vec<ShopRow> = sqlx::query_as(
        "SELECT s.id,(s.enabled AND s.configured),p.last_success,p.last_error,p.retry_at
        FROM shop_state p JOIN source_settings s ON s.id=p.source WHERE s.configured=1 ORDER BY s.id",
    )
    .fetch_all(&state.pool)
    .await?;
    let registry = crate::shops::custom::Registry::load(&state.pool).await?;
    let mut unreadable = unreadable(&state.pool, t).await?;
    let mut shops = Vec::new();
    for (source, enabled, last_success, last_error, retry_at) in rows {
        let Some(shop) = registry.get(&source) else {
            continue;
        };
        let (due, oldest, requested, products, searches) = backlog(&state.pool, shop, t).await?;
        // Only jobs the scheduler runs at all (1.5.2), not resting previews or rejected links.
        let next_due: Option<i64> = sqlx::query_scalar(AssertSqlSafe(format!(
            "SELECT MIN(j.due) FROM {JOBS} WHERE j.source=?1 AND j.due>?2 AND {}",
            queued()
        )))
        .bind(&source)
        .bind(t)
        .fetch_one(&state.pool)
        .await?;
        shops.push(json!({
            "source": source,
            "name": shop.name(),
            "mode": shop.mode(),
            "enabled": enabled,
            "last_success_at": last_success,
            "last_error": last_error,
            "paused_until": (retry_at > t).then_some(retry_at),
            "budget": budget_status(&state.pool, shop, t).await?,
            "backlog": {"due": due, "requested": requested, "products": products, "searches": searches},
            "oldest_due_at": oldest,
            "next_due_at": next_due,
            "worker_seen_at": state.heartbeat.last(shop),
            // Since the last readable price of the shop; null while its prices can be read.
            "unreadable": unreadable.remove(shop.id()).filter(|_| enabled),
        }));
    }
    let runs: Vec<Run> = sqlx::query_as(AssertSqlSafe(format!(
        "SELECT {RUN_COLUMNS} {RUNS} WHERE r.started_at>=? ORDER BY r.started_at DESC,r.id DESC LIMIT 25"
    )))
    .bind(t - RUN_RETENTION)
    .fetch_all(&state.pool)
    .await?;
    let errors: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM job_run WHERE started_at>? AND outcome!='ok'")
            .bind(t - DAY)
            .fetch_one(&state.pool)
            .await?;
    let paused_at: Option<i64> = sqlx::query_scalar(AssertSqlSafe(format!("SELECT {PAUSED_AT}")))
        .fetch_one(&state.pool)
        .await?;
    Ok(Json(json!({
        "paused_at": paused_at,
        "shops": shops,
        "errors_24h": errors,
        "recent_runs": runs,
        "upcoming": upcoming(&state.pool, t, paused_at.is_some()).await?,
        "upcoming_paused": paused_at.is_some(),
    })))
}

/// One fetch run with its game (`wish_id` and `link_id` as stored: a product run has only its link).
#[derive(Serialize, FromRow)]
struct Run {
    id: i64,
    source: String,
    kind: String,
    wish_id: Option<String>,
    link_id: Option<i64>,
    game: Option<String>,
    /// Region of the product of the link, when it has been fetched.
    region: Option<String>,
    started_at: i64,
    duration_ms: i64,
    outcome: String,
    detail: Option<String>,
    /// What the fetch before found when this one found something else (1.1.7, product runs only).
    previous: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    via: Option<String>,
}

const RUNS: &str = "FROM job_run r LEFT JOIN offer_link l ON l.id=r.link_id
    LEFT JOIN wishlist_item w ON w.id=COALESCE(r.wish_id,l.wish_id) LEFT JOIN game g ON g.id=w.game_id
    LEFT JOIN catalog_game c ON c.igdb_id=g.igdb_id";
/// Columns of [`Run`]; the game name is [`eventlog::GAME_NAME`].
const RUN_COLUMNS: &str = "r.id,r.source,r.kind,r.wish_id,r.link_id,
    COALESCE(json_extract(c.payload,'$.name'),g.manual_title) AS game,json_extract(l.latest,'$.region') AS region,
    r.started_at,r.duration_ms,r.outcome,r.detail,r.previous,r.via";
/// `?1` tone (ok, warn or error as in the frontend's outcomeTone, or changed: a found value changed), `?2` LIKE
/// pattern; both optional. `?3` is the start of the retention window: runs pruned on the next fetch stay hidden meanwhile.
const RUN_FILTER: &str = r"WHERE r.started_at>=?3 AND (?1 IS NULL OR ?1='changed' AND r.previous IS NOT NULL OR CASE WHEN r.outcome='ok' THEN 'ok'
    WHEN r.outcome IN ('rate_limited','not_found') THEN 'warn' ELSE 'error' END=?1)
    AND (?2 IS NULL OR COALESCE(json_extract(c.payload,'$.name'),g.manual_title) LIKE ?2 ESCAPE '\'
    OR r.detail LIKE ?2 ESCAPE '\' OR r.source LIKE ?2 ESCAPE '\' OR r.outcome LIKE ?2 ESCAPE '\'
    OR r.kind LIKE ?2 ESCAPE '\')";

#[derive(Deserialize)]
pub(crate) struct RunsQuery {
    tone: Option<String>,
    q: Option<String>,
    page: Option<i64>,
    per_page: Option<i64>,
}

/// GET /api/v1/status/fetch/runs?tone=&q=&page=&per_page=: the fetch history (7 days since 1.2.1), newest first.
pub(crate) async fn runs(
    State(state): State<Shared>,
    query: Result<Query<RunsQuery>, QueryRejection>,
) -> ApiResult<Json<Value>> {
    let Query(query) = query.map_err(|_| eventlog::BAD_FILTER)?;
    let tone = eventlog::choice(query.tone.as_deref(), &["ok", "warn", "error", "changed"])?;
    let pattern = eventlog::pattern(query.q.as_deref())?;
    let (page, per_page) = eventlog::paging(query.page, query.per_page);
    let since = now() - RUN_RETENTION;
    let total: i64 = sqlx::query_scalar(AssertSqlSafe(format!(
        "SELECT COUNT(*) {RUNS} {RUN_FILTER}"
    )))
    .bind(tone)
    .bind(&pattern)
    .bind(since)
    .fetch_one(&state.pool)
    .await?;
    let runs: Vec<Run> = sqlx::query_as(AssertSqlSafe(format!(
        "SELECT {RUN_COLUMNS} {RUNS} {RUN_FILTER} ORDER BY r.started_at DESC,r.id DESC LIMIT ?4 OFFSET ?5"
    )))
    .bind(tone)
    .bind(&pattern)
    .bind(since)
    .bind(per_page)
    .bind((page - 1) * per_page)
    .fetch_all(&state.pool)
    .await?;
    Ok(Json(
        json!({"runs": runs, "total": total, "page": page, "per_page": per_page}),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::jobs::{tests::*, *};
    #[tokio::test]
    async fn the_daily_jobs_setting_overrides_the_default_without_restart() {
        let pool = memory().await;
        add_item(&pool, "wish", "wished").await;
        for n in 0..3 {
            add_link(&pool, "wish", n, 0).await;
        }
        const T0: i64 = 1_800_000_000 - 1_800_000_000 % DAY;
        sqlx::query("UPDATE shop_state SET budget_day=?,jobs_today=25 WHERE source='eneba'")
            .bind(T0 / DAY)
            .execute(&pool)
            .await
            .unwrap();
        assert!(
            claim(&pool, Shop::Eneba, "default", T0, 500)
                .await
                .unwrap()
                .is_some()
        );
        sqlx::query("UPDATE shop_job SET lease_until=0,lease_token=NULL")
            .execute(&pool)
            .await
            .unwrap();
        unpace(&pool).await;
        sqlx::query("UPDATE source_settings SET daily_jobs=26 WHERE id='eneba'")
            .execute(&pool)
            .await
            .unwrap();
        assert!(
            claim(&pool, Shop::Eneba, "setting", T0 + 1, 500)
                .await
                .unwrap()
                .is_none(),
            "26 jobs used of 26"
        );
        let budget = budget_status(&pool, Shop::Eneba, T0 + 1).await.unwrap();
        assert_eq!(budget["limit"], 26);
        assert_eq!(budget["limit_source"], "setting");
        assert_eq!(
            budget["next_at"],
            T0 + DAY,
            "a full budget waits for the next UTC day"
        );
    }

    #[tokio::test]
    async fn fetch_status_reports_pace_next_start_and_runs_per_hour() {
        let pool = memory().await;
        let t = now();
        let today = t - t % DAY;
        add_item(&pool, "wish", "wished").await;
        add_link(&pool, "wish", 0, t + 900).await;
        sqlx::query("UPDATE shop_job SET due=? WHERE link_id IS NULL AND wish_id IS NULL")
            .bind(t + 7200)
            .execute(&pool)
            .await
            .unwrap();
        sqlx::query(
            "UPDATE shop_state SET budget_day=?,jobs_today=3,paced_until=? WHERE source='eneba'",
        )
        .bind(t / DAY)
        .bind(t + 1800)
        .execute(&pool)
        .await
        .unwrap();
        for at in [today, today + 1, today + 3600 * 5, today - 1] {
            sqlx::query("INSERT INTO job_run(source,kind,started_at,duration_ms,outcome) VALUES('eneba','product',?,1,'ok')")
                .bind(at)
                .execute(&pool)
                .await
                .unwrap();
        }
        let budget = budget_status(&pool, Shop::Eneba, t).await.unwrap();
        let expected = default_budget();
        assert_eq!(budget["used"], 3);
        assert_eq!(budget["limit"], expected.0);
        assert_eq!(budget["limit_source"], expected.1);
        assert_eq!(budget["pace_seconds"], pace_gap(t, expected.0 - 3));
        assert_eq!(
            budget["next_at"],
            t + 1800,
            "the product is due but waits for its slot"
        );
        let hours = budget["by_hour"].as_array().unwrap();
        assert_eq!(hours.len(), 24);
        assert_eq!(hours[0], 2);
        assert_eq!(hours[5], 1);
        assert_eq!(hours.iter().map(|h| h.as_i64().unwrap()).sum::<i64>(), 3);
        // A product (3/day at 8 h) and the daily discovery.
        assert_eq!(budget["demand_per_day"], 4);
        sqlx::query("DELETE FROM shop_job")
            .execute(&pool)
            .await
            .unwrap();
        assert!(budget_status(&pool, Shop::Eneba, t).await.unwrap()["next_at"].is_null());
    }
}
