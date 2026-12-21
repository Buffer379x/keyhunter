//! Preisradar (1.4.0): the price history of every wish in one compact read. The page, the count in the navigation and the
//! price outlook of the game page judge it with the same client rules (`price-outlook.ts`), so all three always agree.
use crate::extract::ApiQuery;
use crate::{ApiResult, Shared, now, offers, price_badges};
use axum::{Json, extract::State};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Days of history the outlook reads (`OUTLOOK_DAYS` in price-outlook.ts).
pub(crate) const RADAR_DAYS: i64 = 90;
/// Days of the sale pattern (`PATTERN_DAYS` in sale-pattern.ts): observations are kept for a year.
const YEAR_DAYS: i64 = 365;

#[derive(Serialize)]
pub(crate) struct RadarView {
    /// Server time of the spans (the end of the last day).
    now: i64,
    days: i64,
    target_country: String,
    items: BTreeMap<String, price_badges::TrendSpans>,
}

#[derive(Deserialize)]
pub(crate) struct RadarQuery {
    /// One wish (the game page); without it every wished game.
    id: Option<String>,
    /// `history=year` (1.6.0): the whole stored year instead of the 90 days, for the sale pattern of the game page.
    history: Option<String>,
}

pub(crate) async fn list(
    State(state): State<Shared>,
    ApiQuery(query): ApiQuery<RadarQuery>,
) -> ApiResult<Json<RadarView>> {
    let target = offers::target(&state.pool).await?;
    let ids: Vec<String> = sqlx::query_scalar(
        "SELECT id FROM wishlist_item WHERE state!='owned' AND (?1 IS NULL AND state='wished' OR id=?1)",
    )
    .bind(&query.id)
    .fetch_all(&state.pool)
    .await?;
    let t = now();
    // One game only: a year of every wish would be a large answer nobody reads.
    let days = if query.id.is_some() && query.history.as_deref() == Some("year") {
        YEAR_DAYS
    } else {
        RADAR_DAYS
    };
    let items = price_badges::spans_many(&state, &ids, &target, days, t).await?;
    Ok(Json(RadarView {
        now: t,
        days,
        target_country: target,
        items,
    }))
}
