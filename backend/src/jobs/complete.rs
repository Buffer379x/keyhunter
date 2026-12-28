//! Storing a finished job: next schedule, data, observation, alert events, log and history in one transaction.

use super::{
    DEAD_AFTER, DEAD_BACKOFF, Job, Kind, MAX_SEARCH_PAGES, RETRY_LADDER, RUN_RETENTION, Work,
    attach::{attach, confirm_discovered, enqueue_candidates},
    relevance,
    trend::{effective_interval, price_trend},
};
use crate::{
    DAY, alerts,
    eventlog::{self, Area, GAME_NAME, Level},
    shops::{Product, Shop, ShopError},
};
use sqlx::{AssertSqlSafe, SqlitePool};

/// Discovery keeps at most this many product candidates per shop.
pub(super) const CANDIDATE_LIMIT: i64 = 40_000;

fn next_schedule(
    result: &Result<Work, ShopError>,
    previous_failures: i64,
    t: i64,
    interval: i64,
    jitter: i64,
) -> (i64, i64) {
    match result {
        Ok(Work::Product(_)) => (t + Kind::Product.repeat_after(interval), 0),
        Ok(Work::Search(page)) if page.next_page.is_some() => (t, 0),
        Ok(Work::Search(_)) => (t + Kind::Search.repeat_after(interval), 0),
        Ok(Work::Discovery(_, Some(wait))) => (t + wait, 0),
        Ok(Work::Discovery(_, None)) => (t + Kind::Discovery.repeat_after(interval), 0),
        Err(error) => {
            // Transient errors climb a short ladder; others wait a full interval.
            let retry = match error {
                ShopError::Network | ShopError::Throttled(_) => RETRY_LADDER
                    .get(usize::try_from(previous_failures).unwrap_or(usize::MAX))
                    .copied()
                    .unwrap_or(interval),
                _ => interval,
            };
            (
                t + error.source_pause().max(retry + jitter),
                (previous_failures + 1).min(20),
            )
        }
    }
}

/// Consecutive dead results of a product link after a run (FUNC-13, SCORE-06) and the factor of its next interval: a
/// "not found" or an unreadable page counts, a transient error leaves the count, a success resets it. From
/// [`DEAD_AFTER`] on the link waits [`DEAD_BACKOFF`] intervals, so a delisted product or a broken reader does not take
/// a full share of the budget.
fn dead_link(result: &Result<Work, ShopError>, link: bool, previous: i64) -> (i64, i64) {
    match result {
        Err(ShopError::NotFound | ShopError::Parse) if link => {
            let dead = (previous + 1).min(20);
            (dead, dead_backoff(dead))
        }
        Err(_) => (previous, 1),
        Ok(_) => (0, 1),
    }
}

/// Factor of the interval of a product link with `dead` dead results in a row; the demand estimate uses it too.
pub(super) fn dead_backoff(dead: i64) -> i64 {
    if dead >= DEAD_AFTER { DEAD_BACKOFF } else { 1 }
}

/// What a product fetch found for the history: the lowest price ("1299 ct") or, without one, the availability.
fn found(product: &Product) -> String {
    match crate::pricing::min_cents(product) {
        Some(cents) => format!("{cents} ct"),
        None => product.availability.as_str().to_string(),
    }
}

/// Store a finished job: schedule, data, observation, alert events and history in one transaction.
#[allow(clippy::too_many_arguments)]
pub(super) async fn complete(
    pool: &SqlitePool,
    shop: Shop<'_>,
    job: &Job,
    token: &str,
    mut result: Result<Work, ShopError>,
    t: i64,
    started_at: i64,
    elapsed_ms: i64,
) -> anyhow::Result<()> {
    if let Ok(Work::Search(page)) = &mut result {
        page.next_page = page.next_page.filter(|next| *next <= MAX_SEARCH_PAGES);
    }
    let interval: i64 =
        sqlx::query_scalar("SELECT poll_interval_seconds FROM source_settings WHERE id=?")
            .bind(shop.id())
            .fetch_one(pool)
            .await?;
    let (preview, part): (bool, bool) = sqlx::query_as("SELECT w.state='preview',g.part IS NOT NULL FROM wishlist_item w JOIN game g ON g.id=w.game_id
        WHERE w.id=COALESCE(?,(SELECT wish_id FROM offer_link WHERE id=?))")
        .bind(&job.wish_id).bind(job.link_id).fetch_optional(pool).await?.unwrap_or((false, false));
    let relevance = match &result {
        Ok(Work::Product(product)) => Some(relevance(product)),
        _ => None,
    };
    let trend = match (&result, job.link_id) {
        (Ok(Work::Product(product)), Some(link)) => {
            Some(price_trend(pool, link, product, t).await?)
        }
        _ => None,
    };
    let pace = trend.map_or(1.0, |(_, pace)| pace);
    let interval = effective_interval(interval, preview, pace);
    let jitter = i64::from(u8::from_str_radix(&token[..2], 16).unwrap_or(0) % 31);
    let (dead, backoff) = dead_link(&result, job.link_id.is_some(), job.dead_failures);
    let (due, failures) = next_schedule(&result, job.failures, t, interval * backoff, jitter);
    // The part of an edition is checked once, when the owner asks for it (1.7.0); only a short retry follows by itself.
    let retried = matches!(&result, Err(ShopError::Network | ShopError::Throttled(_)))
        && usize::try_from(job.failures).is_ok_and(|n| n < RETRY_LADDER.len());
    let more = matches!(&result, Ok(Work::Search(page)) if page.next_page.is_some());
    let due = if part && !retried && !more {
        super::ON_REQUEST
    } else {
        due
    };
    // A lower priority (1.3.0) stretches the wait after a successful price check or the last page of a search; retries
    // after errors and continuation pages keep their pace. The factor is read in the same statement that stores the
    // wait, so a priority changed while the job ran is not overwritten (see `rescale_wish`, which skips running jobs).
    let stretch = matches!(&result, Ok(Work::Product(_)))
        || matches!(&result, Ok(Work::Search(page)) if page.next_page.is_none());
    // A search run keeps `initial` until its last page is stored; a product only for one run.
    let keep_initial = job.link_id.is_none()
        && job.wish_id.is_some()
        && !matches!(&result, Ok(Work::Search(page)) if page.next_page.is_none());
    let mut tx = pool.begin().await?;
    let count = sqlx::query(AssertSqlSafe(format!(
        "UPDATE shop_job SET due=CASE WHEN ?1 THEN ?2+MIN((?3-?2)*COALESCE((SELECT {} FROM wishlist_item t
            WHERE t.id=COALESCE(shop_job.wish_id,(SELECT wish_id FROM offer_link WHERE id=shop_job.link_id))),1),MAX(?4,?3-?2)) ELSE ?3 END,
        failures=?5,dead_failures=?6,lease_until=0,lease_token=NULL,requested_at=0,initial=CASE WHEN ?7 THEN initial ELSE 0 END
        WHERE id=?8 AND lease_token=?9 AND lease_until>?2",
        super::ITEM_FACTOR
    )))
    .bind(stretch)
    .bind(t)
    .bind(due)
    .bind(super::PRIORITY_MAX)
    .bind(failures)
    .bind(dead)
    .bind(keep_initial)
    .bind(job.id)
    .bind(token)
    .execute(&mut *tx)
    .await?
    .rows_affected();
    if count == 0 {
        // The lease was revoked or expired; another run owns the job now.
        return Ok(());
    }
    // 1.5.0: a discount of the Xbox Store ends at a known time; the price is read again a minute after the end, not
    // only at the next interval, so the regular price follows soon (until then the old price counts as stale).
    if let Ok(Work::Product(product)) = &result
        && let Some(end) = product
            .offers
            .iter()
            .filter_map(|quote| quote.until)
            .filter(|end| *end > t && !part)
            .min()
    {
        sqlx::query("UPDATE shop_job SET due=MIN(due,?) WHERE id=?")
            .bind(end + 60)
            .bind(job.id)
            .execute(&mut *tx)
            .await?;
    }

    sqlx::query(
        "UPDATE shop_job SET checked_at=?,last_error=?,relevance=COALESCE(?,relevance),pace=COALESCE(?,pace) WHERE id=?",
    )
    .bind(t)
    .bind(result.as_ref().err().map(ShopError::code))
    .bind(relevance)
    .bind(trend.map(|(_, pace)| pace))
    .bind(job.id)
    .execute(&mut *tx)
    .await?;
    let mut measured = None;
    let mut previous = None;
    let detail = match &result {
        Ok(Work::Product(product)) => {
            let link = job.link_id.expect("product job");
            let stored = store_product(&mut tx, link, product, t, trend, false).await?;
            measured = stored.wish.map(|id| (id, link));
            previous = stored.previous;
            set_success(&mut tx, shop, t, false).await?;
            Some(stored.detail)
        }
        Ok(Work::Search(page)) => {
            let id = job.wish_id.as_ref().expect("search job");
            let found = enqueue_candidates(&mut tx, shop, id, &page.urls, t, job.bypass).await?;
            sqlx::query("UPDATE shop_job SET result_count=CASE WHEN search_page=1 THEN ? ELSE COALESCE(result_count,0)+? END, search_page=? WHERE id=?")
                .bind(found).bind(found).bind(page.next_page.unwrap_or(1)).bind(job.id)
                .execute(&mut *tx).await?;
            // What the requested search of a part finds, and its next page, stay at the front: the owner waits for it.
            if part && job.bypass {
                sqlx::query("UPDATE shop_job SET requested_at=?1 WHERE due<=?1 AND source=?2 AND (id=?3
                    OR checked_at IS NULL AND link_id IN (SELECT id FROM offer_link WHERE wish_id=?4))")
                    .bind(t).bind(shop.id()).bind(job.id).bind(id).execute(&mut *tx).await?;
            }
            set_success(&mut tx, shop, t, false).await?;
            Some(format!("Seite {}: {found} Produkte", job.search_page))
        }
        Ok(Work::Discovery(candidates, _)) => {
            // Count once and keep the remaining room here: a count per insert scanned the source's rows each time and
            // held the write lock for half a minute on 20,000 Driffle candidates (1.2.2), so the web UI waited for the pool.
            let stored: i64 =
                sqlx::query_scalar("SELECT count(*) FROM shop_candidate WHERE source=?")
                    .bind(shop.id())
                    .fetch_one(&mut *tx)
                    .await?;
            let mut room = CANDIDATE_LIMIT - stored;
            for (url, key) in candidates {
                if room <= 0 {
                    break;
                }
                let added = sqlx::query(
                    // A key an older version read differently is corrected (1.6.1); an unchanged row is not written.
                    "INSERT INTO shop_candidate(source,url,title_key) VALUES(?,?,?)
                    ON CONFLICT(source,url) DO UPDATE SET title_key=excluded.title_key WHERE title_key!=excluded.title_key",
                )
                .bind(shop.id())
                .bind(url)
                .bind(key)
                .execute(&mut *tx)
                .await?
                .rows_affected();
                room -= i64::try_from(added).unwrap_or(i64::MAX);
            }
            set_success(&mut tx, shop, t, true).await?;
            Some(format!("{} Kandidaten", candidates.len()))
        }
        Err(error) => {
            if let Some(link) = job.link_id {
                sqlx::query("UPDATE offer_link SET last_error=?,attempted_at=? WHERE id=?")
                    .bind(error.code())
                    .bind(t)
                    .bind(link)
                    .execute(&mut *tx)
                    .await?;
            }
            sqlx::query(
                "UPDATE shop_state SET last_error=?,retry_at=MAX(retry_at,?) WHERE source=?",
            )
            .bind(error.code())
            .bind(t + error.source_pause())
            .bind(shop.id())
            .execute(&mut *tx)
            .await?;
            // The shop pauses: checks the owner asked for keep their place at the front until it answers again (1.6.3).
            if error.source_pause() > 0 {
                sqlx::query(
                    "UPDATE shop_job SET requested_at=MAX(requested_at,?) WHERE source=? AND requested_at>?",
                )
                .bind(t + error.source_pause())
                .bind(shop.id())
                .bind(t - super::REQUEST_WINDOW)
                .execute(&mut *tx)
                .await?;
            }
            None
        }
    };
    let kind = Kind::of(job.link_id, job.wish_id.as_deref());
    if let Err(error) = &result {
        let (game, region): (Option<String>, Option<String>) = sqlx::query_as(AssertSqlSafe(format!(
            "SELECT {GAME_NAME},(SELECT json_extract(latest,'$.region') FROM offer_link WHERE id=?2)
            FROM wishlist_item w JOIN game g ON g.id=w.game_id LEFT JOIN catalog_game c ON c.igdb_id=g.igdb_id
            WHERE w.id=COALESCE(?1,(SELECT wish_id FROM offer_link WHERE id=?2))"
        )))
        .bind(&job.wish_id)
        .bind(job.link_id)
        .fetch_optional(&mut *tx)
        .await
        .ok()
        .flatten()
        .unwrap_or_default();
        if let Some((level, message)) =
            failure_entry(shop, kind, game.as_deref(), region.as_deref(), error)
        {
            eventlog::record(&mut *tx, level, Area::Fetch, message).await;
        }
        if dead == DEAD_AFTER && job.dead_failures < DEAD_AFTER {
            eventlog::record_once(
                &mut *tx,
                Level::Warn,
                Area::Fetch,
                dead_entry(shop, game.as_deref(), region.as_deref()),
                eventlog::REPEAT,
            )
            .await;
        }
    }
    sqlx::query("INSERT INTO job_run(source,kind,wish_id,link_id,started_at,duration_ms,outcome,detail,previous) VALUES(?,?,?,?,?,?,?,?,?)")
        .bind(shop.id()).bind(kind.id()).bind(&job.wish_id).bind(job.link_id).bind(started_at).bind(elapsed_ms)
        .bind(result.as_ref().err().map_or("ok", ShopError::code)).bind(detail).bind(previous)
        .execute(&mut *tx).await?;
    sqlx::query("DELETE FROM job_run WHERE started_at<?")
        .bind(t - RUN_RETENTION)
        .execute(&mut *tx)
        .await?;
    // Observation and outbox commit together. The rule reads the current matches using this transaction.
    if let Some((id, link)) = measured {
        alerts::observe(&mut tx, &id, link, t).await?;
    }
    tx.commit().await?;
    if job.link_id.is_none() && job.wish_id.is_none() && result.is_ok() {
        attach(pool, shop).await?;
    }
    Ok(())
}

struct StoredProduct {
    detail: String,
    previous: Option<String>,
    wish: Option<String>,
}

async fn store_product(
    tx: &mut sqlx::Transaction<'_, sqlx::Sqlite>,
    link: i64,
    product: &Product,
    t: i64,
    trend: Option<(f64, f64)>,
    browser: bool,
) -> anyhow::Result<StoredProduct> {
    // What the last fetch found, kept in the history when this one finds something else (1.1.7).
    let before: Option<String> = sqlx::query_scalar("SELECT latest FROM offer_link WHERE id=?")
        .bind(link)
        .fetch_optional(&mut **tx)
        .await?
        .flatten();
    let previous = before
        .and_then(|json| serde_json::from_str::<Product>(&json).ok())
        .map(|old| found(&old));
    let json = serde_json::to_string(product)?;
    let wish: Option<String> = sqlx::query_scalar("UPDATE offer_link SET latest=?,observed_at=?,attempted_at=?,last_error=NULL
    WHERE id=? AND review!='rejected' AND EXISTS(SELECT 1 FROM source_settings s WHERE s.id=source AND s.enabled AND s.configured)
    RETURNING wish_id").bind(json).bind(t).bind(t).bind(link).fetch_optional(&mut **tx).await?;
    if wish.is_some() {
        confirm_discovered(tx, link, product).await?;
        if let Some((score, _)) = trend {
            sqlx::query("UPDATE offer_link SET cheap_score=? WHERE id=?")
                .bind(score)
                .bind(link)
                .execute(&mut **tx)
                .await?;
        }
        let market = product.purchase_country.as_deref().unwrap_or_default();
        if browser {
            // The owner's capture replaces a fetch of the same second. Delete and insert, because the triggers that
            // fill valid_cents and stock_cents (0014, 0028) run on insert only.
            sqlx::query("DELETE FROM price_observation WHERE link_id=? AND observed_at=?")
                .bind(link)
                .bind(t)
                .execute(&mut **tx)
                .await?;
        }
        sqlx::query("INSERT INTO price_observation(link_id,product_id,observed_at,market,fingerprint,offers,activation,availability)
        VALUES(?,?,?,?,?,?,?,?) ON CONFLICT(link_id,observed_at) DO NOTHING")
        .bind(link).bind(&product.id).bind(t).bind(market).bind(product.fingerprint())
        .bind(serde_json::to_string(&product.offers)?).bind(product.activation(market)).bind(product.availability.as_str())
        .execute(&mut **tx).await?;
        sqlx::query("DELETE FROM price_observation WHERE link_id=? AND observed_at<?")
            .bind(link)
            .bind(t - 365 * DAY)
            .execute(&mut **tx)
            .await?;
    }
    let detail = found(product);
    Ok(StoredProduct {
        previous: previous.filter(|old| *old != detail),
        detail,
        wish,
    })
}

/// Save an owner's observation through the same product and alert path as a worker.
pub(crate) async fn record_capture(
    tx: &mut sqlx::Transaction<'_, sqlx::Sqlite>,
    shop: Shop<'_>,
    link: i64,
    product: &Product,
    t: i64,
) -> anyhow::Result<bool> {
    let trend = super::trend::price_trend_on(tx, link, product, t).await?;
    let stored = store_product(tx, link, product, t, Some(trend), true).await?;
    let Some(wish) = stored.wish else {
        return Ok(false);
    };
    // A capture says nothing about whether the server can reach a shop: an automatic shop keeps its error state.
    if !shop.is_server() {
        set_success(tx, shop, t, false).await?;
    }
    // A product fetched just before a manual capture must not overwrite it afterwards.
    // The next automatic check after the shop interval, stretched by the priority of the wish (1.3.0).
    sqlx::query(AssertSqlSafe(format!("UPDATE shop_job SET checked_at=?,last_error=NULL,failures=0,dead_failures=0,relevance=?,pace=?,due=?+
        MIN(?,(SELECT poll_interval_seconds FROM source_settings WHERE id=?)*COALESCE((SELECT {} FROM wishlist_item t
            WHERE t.id=(SELECT wish_id FROM offer_link WHERE id=shop_job.link_id)),1)),lease_until=0,lease_token=NULL,requested_at=0,initial=0
        WHERE link_id=?", super::ITEM_FACTOR)))
        .bind(t).bind(relevance(product)).bind(trend.1).bind(t).bind(super::PRIORITY_MAX).bind(shop.id()).bind(link)
        .execute(&mut **tx).await?;
    sqlx::query("INSERT INTO job_run(source,kind,link_id,started_at,duration_ms,outcome,detail,previous,via)
        VALUES(?,'product',?,?,0,'ok',?,?,'browser')")
        .bind(shop.id()).bind(link).bind(t).bind(stored.detail).bind(stored.previous)
        .execute(&mut **tx).await?;
    sqlx::query("DELETE FROM job_run WHERE started_at<?")
        .bind(t - RUN_RETENTION)
        .execute(&mut **tx)
        .await?;
    alerts::observe(tx, &wish, link, t).await?;
    Ok(true)
}

/// Log entry of a failed shop job: a warning for network errors and rate limits, an error otherwise, with
/// the shop pause it causes. None for `not_found`, which is normal.
fn failure_entry(
    shop: Shop<'_>,
    kind: Kind,
    game: Option<&str>,
    region: Option<&str>,
    error: &ShopError,
) -> Option<(Level, String)> {
    let (level, reason) = match error {
        ShopError::NotFound => return None,
        ShopError::Network => (Level::Warn, "Netzwerkfehler"),
        ShopError::Throttled(_) => (Level::Warn, "Abruflimit erreicht"),
        ShopError::Denied => (Level::Error, "Zugriff verweigert"),
        ShopError::Parse => (Level::Error, "Antwort nicht lesbar"),
    };
    let game = eventlog::quoted(game);
    let what = match (kind, region) {
        (Kind::Product, Some(region)) => format!("Preisabruf für {game} ({region})"),
        (Kind::Product, None) => format!("Preisabruf für {game}"),
        (Kind::Search, _) => format!("Suche nach {game}"),
        (Kind::Discovery, _) => "Discovery".into(),
    };
    let mut message = format!("{}: {what} fehlgeschlagen ({reason})", shop.name());
    let pause = error.source_pause();
    if pause > 0 {
        message += &format!(
            ". Abrufe bei {} pausieren {} Min.",
            shop.name(),
            (pause + 59) / 60
        );
    }
    Some((level, message))
}

/// Log entry when a product link turns dead ([`dead_link`]).
fn dead_entry(shop: Shop<'_>, game: Option<&str>, region: Option<&str>) -> String {
    let game = eventlog::quoted(game);
    let page = match region {
        Some(region) => format!("Produktseite für {game} ({region})"),
        None => format!("Produktseite für {game}"),
    };
    format!(
        "{}: {page} {DEAD_AFTER}-mal in Folge nicht gefunden oder nicht lesbar. Sie wird bis zum nächsten erfolgreichen Abruf nur noch mit {DEAD_BACKOFF}-fachem Abstand geprüft.",
        shop.name()
    )
}

async fn set_success(
    conn: &mut sqlx::SqliteConnection,
    shop: Shop<'_>,
    t: i64,
    discovery: bool,
) -> sqlx::Result<()> {
    sqlx::query("UPDATE shop_state SET last_success=?,last_error=NULL,next_discovery=next_discovery+? WHERE source=?")
        .bind(t).bind(discovery).bind(shop.id()).execute(conn).await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::jobs::{budget::demand, tests::*, *};
    #[test]
    fn transient_errors_climb_a_ladder_and_searches_repeat_weekly() {
        for interval in [900, 28800, 604800] {
            for (failures, wait) in [(0, 120), (1, 600), (2, 3600), (3, interval), (9, interval)] {
                assert_eq!(
                    next_schedule(&Err(ShopError::Network), failures, 100, interval, 0),
                    (100 + wait, failures + 1)
                );
            }
            assert_eq!(
                next_schedule(&Err(ShopError::Parse), 0, 100, interval, 0),
                (100 + interval, 1),
                "a changed page waits a full interval"
            );
            let done = crate::shops::SearchPage {
                urls: vec![],
                next_page: None,
            };
            assert_eq!(
                next_schedule(&Ok(Work::Search(done)), 0, 100, interval, 0),
                (100 + WEEK.max(interval), 0)
            );
            assert_eq!(
                next_schedule(&Ok(Work::Discovery(vec![], None)), 0, 100, interval, 0),
                (100 + DAY.max(interval), 0)
            );
            // Driffle: the next sitemap right away during the first pass, else after the wait it returned.
            assert_eq!(
                next_schedule(&Ok(Work::Discovery(vec![], Some(0))), 0, 100, interval, 0),
                (100, 0)
            );
            assert_eq!(
                next_schedule(
                    &Ok(Work::Discovery(vec![], Some(16200))),
                    0,
                    100,
                    interval,
                    0
                ),
                (16300, 0)
            );
            let page = crate::shops::SearchPage {
                urls: vec![],
                next_page: Some(2),
            };
            assert_eq!(
                next_schedule(&Ok(Work::Search(page)), 0, 100, interval, 0),
                (100, 0)
            );
        }
        assert!(next_schedule(&Err(ShopError::Throttled(90000)), 0, 100, 28800, 0).0 >= 90100);
    }

    #[tokio::test]
    async fn failed_shop_jobs_are_logged_with_shop_game_and_pause_but_not_found_is_not() {
        let pool = empty_queue().await;
        let link = add_link(&pool, "w", 0, 0).await;
        sqlx::query("UPDATE offer_link SET latest=? WHERE id=?")
            .bind(serde_json::to_string(&priced(true)).unwrap())
            .bind(link)
            .execute(&pool)
            .await
            .unwrap();
        for error in [ShopError::NotFound, ShopError::Network, ShopError::Denied] {
            unpace(&pool).await;
            sqlx::raw_sql("UPDATE shop_state SET retry_at=0; UPDATE shop_job SET due=0")
                .execute(&pool)
                .await
                .unwrap();
            let job = claim(&pool, Shop::Eneba, "aa", now(), 1000)
                .await
                .unwrap()
                .unwrap();
            complete(&pool, Shop::Eneba, &job, "aa", Err(error), now(), now(), 1)
                .await
                .unwrap();
        }
        let entries: Vec<(String, String, String)> =
            sqlx::query_as("SELECT level,area,message FROM event_log ORDER BY id")
                .fetch_all(&pool)
                .await
                .unwrap();
        let entry = |level: &str, message: &str| (level.into(), "Abruf".into(), message.into());
        assert_eq!(
            entries,
            [
                entry(
                    "warn",
                    "Eneba: Preisabruf für „w“ (Global) fehlgeschlagen (Netzwerkfehler)"
                ),
                entry(
                    "error",
                    "Eneba: Preisabruf für „w“ (Global) fehlgeschlagen (Zugriff verweigert). Abrufe bei Eneba pausieren 60 Min."
                ),
            ]
        );
    }

    /// FUNC-13 / SCORE-06: five dead results in a row stretch the interval fourfold and log once; a success resets it.
    #[tokio::test]
    async fn dead_links_back_off_after_five_failures_and_recover_func13() {
        let pool = memory().await;
        add_item(&pool, "w", "wished").await;
        let link = add_link(&pool, "w", 0, 0).await;
        let interval: i64 = sqlx::query_scalar(
            "SELECT poll_interval_seconds FROM source_settings WHERE id='eneba'",
        )
        .fetch_one(&pool)
        .await
        .unwrap();
        let wait = |t: i64| {
            let pool = pool.clone();
            async move {
                let due: i64 = sqlx::query_scalar("SELECT due FROM shop_job WHERE link_id=?")
                    .bind(link)
                    .fetch_one(&pool)
                    .await
                    .unwrap();
                due - t
            }
        };
        let logged = || {
            let pool = pool.clone();
            async move {
                sqlx::query_scalar::<_, i64>(
                    "SELECT COUNT(*) FROM event_log WHERE message LIKE '%5-mal in Folge%'",
                )
                .fetch_one(&pool)
                .await
                .unwrap()
            }
        };
        let mut t = 1_800_000_000;
        for (n, error) in [
            ShopError::NotFound,
            ShopError::Parse,
            ShopError::NotFound,
            ShopError::NotFound,
        ]
        .into_iter()
        .enumerate()
        {
            finish(&pool, link, Err(error), t).await;
            assert_eq!(wait(t).await, interval, "dead result {}", n + 1);
            t += interval;
        }
        assert_eq!(logged().await, 0);
        finish(&pool, link, Err(ShopError::NotFound), t).await;
        assert_eq!(wait(t).await, 4 * interval, "the fifth one backs off");
        assert_eq!(logged().await, 1);
        t += 4 * interval;
        finish(&pool, link, Err(ShopError::Parse), t).await;
        assert_eq!(wait(t).await, 4 * interval);
        assert_eq!(logged().await, 1, "logged once");
        // A transient error neither counts nor resets, and is not stretched (its ladder is used up by now).
        t += 4 * interval;
        finish(&pool, link, Err(ShopError::Network), t).await;
        assert_eq!(wait(t).await, interval);
        t += interval;
        finish(&pool, link, Ok(Work::Product(Box::new(priced(true)))), t).await;
        let dead: i64 = sqlx::query_scalar("SELECT dead_failures FROM shop_job WHERE link_id=?")
            .bind(link)
            .fetch_one(&pool)
            .await
            .unwrap();
        assert_eq!(dead, 0, "a success resets the count");
        t += interval;
        finish(&pool, link, Err(ShopError::NotFound), t).await;
        assert_eq!(wait(t).await, interval);
        // Searches and discoveries never count as dead links.
        assert_eq!(dead_link(&Err(ShopError::Parse), false, 9), (9, 1));
        assert_eq!(dead_link(&Err(ShopError::Network), true, 6), (6, 1));
    }

    /// 1.1.7: a product run keeps what the last fetch found when it finds something else: price or availability.
    #[tokio::test]
    async fn a_product_run_keeps_the_previous_value_when_it_changed() {
        let pool = memory().await;
        add_item(&pool, "w", "wished").await;
        let link = add_link(&pool, "w", 0, 0).await;
        let with = |cents: Option<i64>| {
            let mut product = priced(true);
            match cents {
                Some(cents) => product.offers[0].cents = cents,
                None => {
                    product.offers.clear();
                    product.availability = crate::shops::Availability::SoldOut;
                }
            }
            Ok(Work::Product(Box::new(product)))
        };
        let mut t = now();
        for cents in [Some(2000), Some(2000), Some(1899), None, Some(2150)] {
            finish(&pool, link, with(cents), t).await;
            t += 60;
        }
        finish(&pool, link, Err(ShopError::Network), t).await;
        let runs: Vec<(Option<String>, Option<String>)> =
            sqlx::query_as("SELECT previous,detail FROM job_run ORDER BY id")
                .fetch_all(&pool)
                .await
                .unwrap();
        let run = |previous: Option<&str>, detail: Option<&str>| {
            (previous.map(str::to_string), detail.map(str::to_string))
        };
        assert_eq!(
            runs,
            [
                run(None, Some("2000 ct")),
                run(None, Some("2000 ct")),
                run(Some("2000 ct"), Some("1899 ct")),
                run(Some("1899 ct"), Some("sold_out")),
                run(Some("sold_out"), Some("2150 ct")),
                run(None, None),
            ]
        );
    }

    /// 1.2.1: a capture in the same second as a fetch replaces its observation with the trend columns of the new
    /// price, and does not report an automatic shop as reachable.
    #[tokio::test]
    async fn a_capture_replaces_a_fetch_of_the_same_second_and_keeps_the_shop_error() {
        let pool = memory().await;
        add_item(&pool, "w", "wished").await;
        let link = add_link(&pool, "w", 0, 0).await;
        let t = now();
        finish(&pool, link, Ok(Work::Product(Box::new(priced(true)))), t).await;
        sqlx::query("UPDATE shop_state SET last_error='access_denied' WHERE source='eneba'")
            .execute(&pool)
            .await
            .unwrap();
        let mut captured = priced(true);
        captured.offers[0].cents -= 101;
        let mut tx = pool.begin().await.unwrap();
        assert!(
            record_capture(&mut tx, Shop::Eneba, link, &captured, t)
                .await
                .unwrap()
        );
        tx.commit().await.unwrap();
        let rows: Vec<(Option<i64>, Option<i64>)> =
            sqlx::query_as("SELECT valid_cents,stock_cents FROM price_observation WHERE link_id=?")
                .bind(link)
                .fetch_all(&pool)
                .await
                .unwrap();
        let cents = Some(captured.offers[0].cents);
        assert_eq!(rows, [(cents, cents)]);
        let error: Option<String> =
            sqlx::query_scalar("SELECT last_error FROM shop_state WHERE source='eneba'")
                .fetch_one(&pool)
                .await
                .unwrap();
        assert_eq!(error.as_deref(), Some("access_denied"));
    }

    /// FUNC-13 follow-up: the demand behind "Abrufe heute" counts a dead link with the same stretched interval as the
    /// scheduler, so the per-shop "zu knapp" is not raised by checks that no longer happen.
    #[tokio::test]
    async fn demand_counts_dead_links_with_the_backed_off_interval_func13() {
        let pool = memory().await;
        add_item(&pool, "w", "wished").await;
        add_link(&pool, "w", 0, 0).await;
        let dead = add_link(&pool, "w", 1, 0).await;
        let interval: i64 = sqlx::query_scalar(
            "SELECT poll_interval_seconds FROM source_settings WHERE id='eneba'",
        )
        .fetch_one(&pool)
        .await
        .unwrap();
        let per_day = DAY as f64 / interval as f64;
        // Two product checks and the shop's discovery.
        let base = demand(&pool, Shop::Eneba, 0).await.unwrap();
        assert!(base > 2.0 * per_day, "{base}");
        for failures in [DEAD_AFTER - 1, DEAD_AFTER, 20] {
            sqlx::query("UPDATE shop_job SET dead_failures=? WHERE link_id=?")
                .bind(failures)
                .bind(dead)
                .execute(&pool)
                .await
                .unwrap();
            let expected = base - per_day + per_day / dead_backoff(failures) as f64;
            assert_eq!(
                demand(&pool, Shop::Eneba, 0).await.unwrap(),
                expected,
                "{failures}"
            );
        }
        let (_, backoff) = dead_link(&Err(ShopError::NotFound), true, DEAD_AFTER - 1);
        assert_eq!(backoff, DEAD_BACKOFF, "the scheduler uses the same factor");
        sqlx::query("UPDATE shop_job SET dead_failures=0 WHERE link_id=?")
            .bind(dead)
            .execute(&pool)
            .await
            .unwrap();
        assert_eq!(
            demand(&pool, Shop::Eneba, 0).await.unwrap(),
            base,
            "recovered"
        );
    }
}
