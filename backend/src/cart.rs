//! Shopping cart (0.8.0): wishes the owner plans to buy together. The cart stores only which wishes
//! are in it; prices come from the same saved observations as the wishlist badges, so they follow
//! every new shop check.

use crate::extract::{ApiJson, ApiPath};
use crate::price_badges::ShopOffers;
use crate::{
    ApiError, ApiResult, Shared,
    eventlog::{self, Area, Level},
    now,
    wishlist::WishlistItem,
};
use axum::{Json, extract::State, http::StatusCode};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Serialize)]
pub(crate) struct CartEntry {
    added_at: i64,
    /// The shop chosen in the cart; `None`: the cheapest one (0.8.1).
    source: Option<String>,
    /// `world`: the cheapest offer of any region; `home`: valid in the target country (0.8.1).
    scope: String,
    /// Each shop's best offers for this wish, so the cart can switch shop and scope at once.
    offers: BTreeMap<String, ShopOffers>,
    #[serde(flatten)]
    item: WishlistItem,
}

/// The cart, oldest first, each wish with its current price badge.
pub(crate) async fn list(State(state): State<Shared>) -> ApiResult<Json<Vec<CartEntry>>> {
    let rows: Vec<(String, i64, Option<String>, String)> = sqlx::query_as(
        "SELECT k.wish_id,k.added_at,k.source,k.scope FROM cart_item k JOIN wishlist_item w ON w.id=k.wish_id
        WHERE w.state='wished' ORDER BY k.added_at,k.rowid",
    )
    .fetch_all(&state.pool)
    .await?;
    let ids: Vec<String> = rows.iter().map(|(id, ..)| id.clone()).collect();
    let mut items = crate::wishlist::items(&state, &ids).await?;
    let target = crate::offers::target(&state.pool).await?;
    let mut offers = crate::price_badges::shop_offers(&state, &ids, &target).await?;
    Ok(Json(
        rows.into_iter()
            .filter_map(|(id, added_at, source, scope)| {
                let at = items.iter().position(|item| item.id == id)?;
                Some(CartEntry {
                    added_at,
                    source,
                    scope,
                    offers: offers.remove(&id).unwrap_or_default(),
                    item: items.swap_remove(at),
                })
            })
            .collect(),
    ))
}

#[derive(Deserialize)]
pub(crate) struct AddInput {
    wish_id: String,
    /// A shop from the Angebote tab (0.8.1); absent: the cheapest one.
    #[serde(default)]
    source: Option<String>,
    #[serde(default)]
    scope: Option<String>,
}

/// Shop and scope of a cart entry, checked: a known shop or `None`, and `home` or `world`.
fn choice(
    registry: &crate::shops::custom::Registry,
    source: Option<String>,
    scope: Option<String>,
) -> ApiResult<(Option<String>, String)> {
    let scope = scope.unwrap_or_else(|| "world".into());
    if !matches!(scope.as_str(), "home" | "world")
        || source
            .as_deref()
            .is_some_and(|id| registry.get(id).is_none())
    {
        return Err(ApiError(
            StatusCode::BAD_REQUEST,
            "Unbekannter Shop oder ungültige Preisgrundlage.",
        ));
    }
    Ok((source, scope))
}

const NOT_A_WISH: ApiError = ApiError(
    StatusCode::NOT_FOUND,
    "Nur Spiele der Wunschliste können in den Warenkorb.",
);

pub(crate) async fn add(
    State(state): State<Shared>,
    ApiJson(input): ApiJson<AddInput>,
) -> ApiResult<StatusCode> {
    let registry = crate::shops::custom::Registry::load(&state.pool).await?;
    let (source, scope) = choice(&registry, input.source, input.scope)?;
    let added = sqlx::query(
        "INSERT INTO cart_item(wish_id,added_at,source,scope) SELECT id,?1,?2,?3 FROM wishlist_item WHERE id=?4 AND state='wished'
        AND (?2 IS NULL OR EXISTS (SELECT 1 FROM source_settings s WHERE s.id=?2 AND s.kind='shop'))
        ON CONFLICT(wish_id) DO NOTHING",
    )
    .bind(now())
    .bind(source)
    .bind(scope)
    .bind(&input.wish_id)
    .execute(&state.pool)
    .await?
    .rows_affected();
    if added == 1 {
        let game = eventlog::game(&state.pool, &input.wish_id).await;
        eventlog::record(
            &state.pool,
            Level::Info,
            Area::Cart,
            format!("{game} in den Warenkorb gelegt"),
        )
        .await;
        return Ok(StatusCode::CREATED);
    }
    let wished: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM wishlist_item WHERE id=? AND state='wished')",
    )
    .bind(&input.wish_id)
    .fetch_one(&state.pool)
    .await?;
    Err(if wished {
        ApiError(
            StatusCode::CONFLICT,
            "Dieses Spiel liegt schon im Warenkorb.",
        )
    } else {
        NOT_A_WISH
    })
}

#[derive(Deserialize)]
pub(crate) struct ChangeInput {
    /// `null`: back to the cheapest shop.
    source: Option<String>,
    scope: String,
}

/// Shop and price scope of one entry (cart page switch and shop choice, or an offer from the Angebote tab).
pub(crate) async fn change(
    State(state): State<Shared>,
    ApiPath(id): ApiPath<String>,
    ApiJson(input): ApiJson<ChangeInput>,
) -> ApiResult<StatusCode> {
    let registry = crate::shops::custom::Registry::load(&state.pool).await?;
    let (source, scope) = choice(&registry, input.source, Some(input.scope))?;
    let changed = sqlx::query("UPDATE cart_item SET source=?1,scope=?2 WHERE wish_id=?3
        AND (?1 IS NULL OR EXISTS (SELECT 1 FROM source_settings s WHERE s.id=?1 AND s.kind='shop'))")
        .bind(&source)
        .bind(&scope)
        .bind(&id)
        .execute(&state.pool)
        .await?
        .rows_affected();
    if changed == 0 {
        return Err(NOT_IN_CART);
    }
    let shop = source
        .as_deref()
        .and_then(|id| registry.get(id))
        .map_or("günstigster Shop", crate::shops::Shop::name);
    let basis = if scope == "home" {
        "gültig im Zielland"
    } else {
        "jede Region"
    };
    let game = eventlog::game(&state.pool, &id).await;
    eventlog::record(
        &state.pool,
        Level::Info,
        Area::Cart,
        format!("{game} im Warenkorb umgestellt: {shop}, {basis}"),
    )
    .await;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
pub(crate) struct ChosenOffer {
    wish_id: String,
    source: String,
    scope: String,
}
#[derive(Deserialize)]
pub(crate) struct SeenEntry {
    wish_id: String,
    source: Option<String>,
    scope: String,
}
#[derive(Deserialize)]
pub(crate) struct ChangeManyInput {
    /// The whole cart the combination was computed from.
    expected: Vec<SeenEntry>,
    choices: Vec<ChosenOffer>,
}

/// PUT /cart (1.6.0): shop and scope of several entries at once, for "Günstigste Kombination". All of them or none, and only
/// while the cart still is the one the owner saw: every entry matters for the fees per order, the unchanged ones too.
pub(crate) async fn change_many(
    State(state): State<Shared>,
    ApiJson(input): ApiJson<ChangeManyInput>,
) -> ApiResult<StatusCode> {
    let count = input.choices.len();
    let wishes: BTreeSet<&str> = input.choices.iter().map(|c| c.wish_id.as_str()).collect();
    if count == 0 || wishes.len() != count {
        return Err(ApiError(
            StatusCode::BAD_REQUEST,
            "Keine oder eine doppelte Auswahl zum Übernehmen.",
        ));
    }
    const CHANGED: ApiError = ApiError(
        StatusCode::CONFLICT,
        "Der Warenkorb hat sich geändert. Bitte die Kombination neu prüfen.",
    );
    let registry = crate::shops::custom::Registry::load(&state.pool).await?;
    let mut expected: Vec<(String, Option<String>, String)> = input
        .expected
        .into_iter()
        .map(|entry| (entry.wish_id, entry.source, entry.scope))
        .collect();
    expected.sort();
    // The write lock comes before the read, so the cart cannot change in between.
    let mut tx = state.pool.begin_with("BEGIN IMMEDIATE").await?;
    let mut saved: Vec<(String, Option<String>, String)> = sqlx::query_as(
        "SELECT k.wish_id,k.source,k.scope FROM cart_item k JOIN wishlist_item w ON w.id=k.wish_id WHERE w.state='wished'",
    )
    .fetch_all(&mut *tx)
    .await?;
    saved.sort();
    let known: BTreeSet<&str> = saved.iter().map(|(id, ..)| id.as_str()).collect();
    if saved != expected || !wishes.is_subset(&known) {
        return Err(CHANGED);
    }
    for entry in input.choices {
        let (source, scope) = choice(&registry, Some(entry.source), Some(entry.scope))?;
        let changed = sqlx::query(
            "UPDATE cart_item SET source=?1,scope=?2 WHERE wish_id=?3
            AND EXISTS (SELECT 1 FROM source_settings s WHERE s.id=?1 AND s.kind='shop')",
        )
        .bind(&source)
        .bind(&scope)
        .bind(&entry.wish_id)
        .execute(&mut *tx)
        .await?
        .rows_affected();
        if changed == 0 {
            return Err(CHANGED);
        }
    }
    tx.commit().await?;
    eventlog::record(
        &state.pool,
        Level::Info,
        Area::Cart,
        if count == 1 {
            "Günstigste Kombination im Warenkorb übernommen: 1 Spiel umgestellt".into()
        } else {
            format!("Günstigste Kombination im Warenkorb übernommen: {count} Spiele umgestellt")
        },
    )
    .await;
    Ok(StatusCode::NO_CONTENT)
}

const NOT_IN_CART: ApiError = ApiError(
    StatusCode::NOT_FOUND,
    "Dieses Spiel liegt nicht im Warenkorb.",
);

pub(crate) async fn remove(
    State(state): State<Shared>,
    ApiPath(id): ApiPath<String>,
) -> ApiResult<StatusCode> {
    let removed = sqlx::query("DELETE FROM cart_item WHERE wish_id=?")
        .bind(&id)
        .execute(&state.pool)
        .await?
        .rows_affected();
    if removed == 0 {
        return Err(NOT_IN_CART);
    }
    let game = eventlog::game(&state.pool, &id).await;
    eventlog::record(
        &state.pool,
        Level::Info,
        Area::Cart,
        format!("{game} aus dem Warenkorb entfernt"),
    )
    .await;
    Ok(StatusCode::NO_CONTENT)
}
