//! The page "Prüfen" (1.6.1): every product mapping that waits for the owner, over all wishes, in one list.
//!
//! The rule is the one of a game's tab Zuordnungen: not confirmed for exactly this product, renamed by the shop since the
//! confirmation, or held by another game too. Rejected mappings and switched-off shops are left out. A decision goes through
//! the endpoint of the tab ([`crate::offers::review`]).

use crate::{
    ApiResult, Shared,
    offers::{self, Assigned, Link, Wish},
    pricing,
    shops::{Product, Shop, custom::Registry},
};
use axum::{Json, extract::State};
use serde_json::{Value, json};
use sqlx::SqlitePool;
use std::collections::{BTreeMap, BTreeSet, HashMap};

/// One open mapping with what decides about it.
struct Open {
    wish_id: String,
    link: Link,
    product: Product,
    confirmed: bool,
    elsewhere: Vec<Assigned>,
}

struct Reviews {
    open: Vec<Open>,
    /// Mappings without product data yet: nothing to check so far.
    waiting: usize,
    wishes: BTreeMap<String, Wish>,
}

async fn load(pool: &SqlitePool) -> sqlx::Result<Reviews> {
    let ids: String =
        sqlx::query_scalar("SELECT json_group_array(id) FROM wishlist_item WHERE state='wished'")
            .fetch_one(pool)
            .await?;
    let wishes = offers::wishes(pool, &ids).await?;
    let links = offers::links_of_items(pool, &ids).await?;
    let assigned = offers::assignments(pool).await?;
    let mut holders: HashMap<String, Vec<&Assigned>> = HashMap::new();
    for entry in &assigned {
        holders.entry(entry.key()).or_default().push(entry);
    }
    let mut open = Vec::new();
    let mut waiting = 0;
    for (wish_id, links) in links {
        let Some(wish) = wishes.get(&wish_id) else {
            continue;
        };
        for link in links {
            if link.review == "rejected" || !link.enabled {
                continue;
            }
            let Some(product) = link.product() else {
                waiting += 1;
                continue;
            };
            let mut elsewhere: Vec<Assigned> = Vec::new();
            for entry in holders
                .get(&offers::product_key(&link.source, link.url()))
                .into_iter()
                .flatten()
            {
                if !entry.of(&wish_id) && !elsewhere.iter().any(|seen| seen.same_wish(entry)) {
                    elsewhere.push((*entry).clone());
                }
            }
            let confirmed = link.confirmed(wish, &product);
            if confirmed && link.renamed(&product).is_none() && elsewhere.is_empty() {
                continue;
            }
            open.push(Open {
                wish_id: wish_id.clone(),
                link,
                product,
                confirmed,
                elsewhere,
            });
        }
    }
    Ok(Reviews {
        open,
        waiting,
        wishes,
    })
}

/// Number of open mappings, for the navigation.
pub(crate) async fn count(pool: &SqlitePool) -> sqlx::Result<usize> {
    Ok(load(pool).await?.open.len())
}

/// GET /api/v1/reviews: the open mappings, by game name.
pub(crate) async fn list(State(state): State<Shared>) -> ApiResult<Json<Value>> {
    let target = offers::target(&state.pool).await?;
    let registry = Registry::load(&state.pool).await?;
    let reviews = load(&state.pool).await?;
    let ids: Vec<&String> = reviews
        .open
        .iter()
        .map(|entry| &entry.wish_id)
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();
    let wishes: Vec<&Wish> = ids.iter().map(|id| &reviews.wishes[*id]).collect();
    let peers: HashMap<&String, _> = ids
        .iter()
        .copied()
        .zip(offers::peers_of(&state.pool, &wishes).await?)
        .collect();
    let mut items = Vec::new();
    for entry in &reviews.open {
        let wish = &reviews.wishes[&entry.wish_id];
        let Open {
            wish_id,
            link,
            product,
            confirmed,
            elsewhere,
        } = entry;
        let mismatch = wish.mismatches(product, &peers[wish_id]);
        let shop = registry.get(&link.source);
        let (game, cover_url) = wish.title();
        items.push((
            game.to_lowercase(),
            link.id,
            json!({
                "id": link.id,
                "wish_id": wish_id,
                "game": game,
                "cover_url": cover_url,
                "platform_id": wish.platform_id(),
                "source": link.source,
                "name": shop.map(Shop::name),
                "url": link.url(),
                "review": if *confirmed { "confirmed" } else { "pending" },
                "can_confirm": mismatch.is_empty(),
                "mismatch": mismatch,
                "manual_allowed": wish.takes_key(product),
                "renamed": link.renamed(product).map(|from| json!({"from": from, "to": product.name})),
                "assigned_elsewhere": elsewhere,
                "product": {
                    "name": product.name,
                    "region": product.region,
                    "activation": product.activation(&target),
                    "availability": product.availability,
                },
                "cents": pricing::min_cents(product),
            }),
        ));
    }
    items.sort_by(|a, b| (&a.0, a.1).cmp(&(&b.0, b.1)));
    Ok(Json(json!({
        "items": items.into_iter().map(|(_, _, item)| item).collect::<Vec<_>>(),
        "waiting": reviews.waiting,
        "target_country": target,
    })))
}
