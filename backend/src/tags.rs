//! Own tags of the wishes (1.3.0): a name and a colour of a fixed palette. A wish has up to [`PER_WISH`] tags; the
//! list loads them in the same statement as the wishes (`items_sql!` in [`crate::wishlist`]), so its statement count
//! does not grow with the list (CODE-08).

use crate::extract::{ApiJson, ApiPath};
use crate::{ApiError, ApiResult, Shared, now, wishlist};
use axum::{Json, extract::State, http::StatusCode};
use serde::{Deserialize, Serialize};

/// Colours of the palette (frontend: `--tag-*` in styles/tokens.css), in the order a new tag gets them.
pub(crate) const COLORS: [&str; 8] = [
    "blue", "teal", "green", "yellow", "orange", "pink", "purple", "grey",
];
/// Tags of one wish at most.
pub(crate) const PER_WISH: usize = 10;
/// Tags in all at most.
const TOTAL: i64 = 100;
/// Longest name (characters).
const NAME_MAX: usize = 30;

/// A tag of a wish, as the wishlist sends it.
#[derive(Clone, Serialize, Deserialize)]
pub(crate) struct TagRef {
    pub(crate) id: i64,
    pub(crate) name: String,
    pub(crate) color: String,
}

/// A tag in the list of all tags, with the number of wishes on the wishlist that carry it.
#[derive(Serialize, sqlx::FromRow)]
pub(crate) struct Tag {
    id: i64,
    name: String,
    color: String,
    count: i64,
}

/// The name as stored: inner white space collapsed, trimmed; refused when empty, too long or with control characters.
pub(crate) fn clean_name(raw: &str) -> ApiResult<String> {
    let name = raw.split_whitespace().collect::<Vec<_>>().join(" ");
    if name.is_empty() {
        return Err(ApiError(
            StatusCode::BAD_REQUEST,
            "Der Tag braucht einen Namen.",
        ));
    }
    if name.chars().count() > NAME_MAX || name.chars().any(char::is_control) {
        return Err(ApiError(
            StatusCode::BAD_REQUEST,
            "Ein Tag hat höchstens 30 Zeichen.",
        ));
    }
    Ok(name)
}

/// The key that makes a name unique: its lower case (Unicode), so names differing only in case are one tag.
fn fold(name: &str) -> String {
    // Lower case leaves a final sigma apart from the other one.
    name.to_lowercase().replace('ς', "σ")
}

const TAKEN: ApiError = ApiError(
    StatusCode::CONFLICT,
    "Einen Tag mit diesem Namen gibt es schon.",
);

/// A write that lost the race for a name to another request is a conflict, not a server error.
fn taken(error: sqlx::Error) -> ApiError {
    if error
        .as_database_error()
        .is_some_and(|error| error.is_unique_violation())
    {
        TAKEN
    } else {
        error.into()
    }
}

fn check_color(color: &str) -> ApiResult<()> {
    if COLORS.contains(&color) {
        Ok(())
    } else {
        Err(ApiError(StatusCode::BAD_REQUEST, "Unbekannte Farbe."))
    }
}

macro_rules! list_sql {
    ($suffix:literal) => {
        concat!(
            "SELECT t.id,t.name,t.color,(SELECT COUNT(*) FROM wish_tag x JOIN wishlist_item w ON w.id=x.wish_id WHERE x.tag_id=t.id AND w.state='wished') AS count FROM tag t",
            $suffix
        )
    };
}

/// `GET /tags`: every tag by name, with the number of wishes carrying it.
pub(crate) async fn list(State(state): State<Shared>) -> ApiResult<Json<Vec<Tag>>> {
    Ok(Json(
        sqlx::query_as(list_sql!(" ORDER BY t.name COLLATE NOCASE"))
            .fetch_all(&state.pool)
            .await?,
    ))
}

async fn one(conn: &mut sqlx::SqliteConnection, id: i64) -> ApiResult<Tag> {
    sqlx::query_as(list_sql!(" WHERE t.id=?"))
        .bind(id)
        .fetch_optional(conn)
        .await?
        .ok_or(ApiError(StatusCode::NOT_FOUND, "Tag nicht gefunden."))
}

/// The colour a new tag gets: the first of the palette that the fewest tags use.
async fn next_color(conn: &mut sqlx::SqliteConnection) -> ApiResult<&'static str> {
    let used: Vec<(String, i64)> = sqlx::query_as("SELECT color,COUNT(*) FROM tag GROUP BY color")
        .fetch_all(&mut *conn)
        .await?;
    let count = |color: &str| used.iter().find(|(c, _)| c == color).map_or(0, |(_, n)| *n);
    Ok(COLORS
        .iter()
        .copied()
        .min_by_key(|color| count(color))
        .unwrap_or(COLORS[0]))
}

/// The id of the tag with this name (any case), created when it does not exist yet.
async fn find_or_create(
    conn: &mut sqlx::SqliteConnection,
    name: &str,
    color: Option<&str>,
) -> ApiResult<i64> {
    if let Some(id) = sqlx::query_scalar("SELECT id FROM tag WHERE fold=?")
        .bind(fold(name))
        .fetch_optional(&mut *conn)
        .await?
    {
        return Ok(id);
    }
    let total: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM tag")
        .fetch_one(&mut *conn)
        .await?;
    if total >= TOTAL {
        return Err(ApiError(
            StatusCode::CONFLICT,
            "Es gibt schon 100 Tags. Lösche zuerst einen, den du nicht mehr brauchst.",
        ));
    }
    let color = match color {
        Some(color) => color,
        None => next_color(conn).await?,
    };
    sqlx::query_scalar("INSERT INTO tag(name,fold,color,created_at) VALUES(?,?,?,?) RETURNING id")
        .bind(name)
        .bind(fold(name))
        .bind(color)
        .bind(now())
        .fetch_one(&mut *conn)
        .await
        .map_err(taken)
}

#[derive(Deserialize)]
pub(crate) struct TagInput {
    name: String,
    color: Option<String>,
}

/// `POST /tags`: a new tag (an existing one of the same name is refused).
pub(crate) async fn create(
    State(state): State<Shared>,
    ApiJson(input): ApiJson<TagInput>,
) -> ApiResult<(StatusCode, Json<Tag>)> {
    let name = clean_name(&input.name)?;
    if let Some(color) = &input.color {
        check_color(color)?;
    }
    let mut tx = state.pool.begin_with("BEGIN IMMEDIATE").await?;
    let exists: bool = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM tag WHERE fold=?)")
        .bind(fold(&name))
        .fetch_one(&mut *tx)
        .await?;
    if exists {
        return Err(TAKEN);
    }
    let id = find_or_create(&mut tx, &name, input.color.as_deref()).await?;
    let tag = one(&mut tx, id).await?;
    tx.commit().await?;
    Ok((StatusCode::CREATED, Json(tag)))
}

/// `PUT /tags/{id}`: rename a tag or change its colour; every wish keeps it.
pub(crate) async fn update(
    State(state): State<Shared>,
    ApiPath(id): ApiPath<i64>,
    ApiJson(input): ApiJson<TagInput>,
) -> ApiResult<Json<Tag>> {
    let name = clean_name(&input.name)?;
    let color = input.color.as_deref().unwrap_or_default();
    if input.color.is_some() {
        check_color(color)?;
    }
    let mut tx = state.pool.begin_with("BEGIN IMMEDIATE").await?;
    let used: bool = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM tag WHERE fold=? AND id!=?)")
        .bind(fold(&name))
        .bind(id)
        .fetch_one(&mut *tx)
        .await?;
    if used {
        return Err(TAKEN);
    }
    let changed = sqlx::query("UPDATE tag SET name=?,fold=?,color=COALESCE(?,color) WHERE id=?")
        .bind(&name)
        .bind(fold(&name))
        .bind(input.color.as_deref())
        .bind(id)
        .execute(&mut *tx)
        .await
        .map_err(taken)?
        .rows_affected();
    if changed == 0 {
        return Err(ApiError(StatusCode::NOT_FOUND, "Tag nicht gefunden."));
    }
    let tag = one(&mut tx, id).await?;
    tx.commit().await?;
    Ok(Json(tag))
}

/// `DELETE /tags/{id}`: the tag and its use on every wish.
pub(crate) async fn remove(
    State(state): State<Shared>,
    ApiPath(id): ApiPath<i64>,
) -> ApiResult<StatusCode> {
    let changed = sqlx::query("DELETE FROM tag WHERE id=?")
        .bind(id)
        .execute(&state.pool)
        .await?
        .rows_affected();
    if changed == 0 {
        return Err(ApiError(StatusCode::NOT_FOUND, "Tag nicht gefunden."));
    }
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
pub(crate) struct WishTagsInput {
    /// Tags to give the wish, by name; unknown names become new tags.
    #[serde(default)]
    add: Vec<String>,
    /// Existing tags to give the wish, by id (1.3.1, the boxes of the game page); an id that is gone is ignored, so a page
    /// with an older list never brings back a deleted tag or the old name of a renamed one.
    #[serde(default)]
    add_ids: Vec<i64>,
    /// Tags to take off, by id (an id that is gone is ignored).
    #[serde(default)]
    remove: Vec<i64>,
}

const TOO_MANY: ApiError = ApiError(StatusCode::BAD_REQUEST, "Ein Spiel hat höchstens 10 Tags.");

/// Give a wish these tags in addition to its own (by name, any case; new ones created) in the caller's transaction.
/// Refused as a whole when a name is invalid or the wish would carry more than [`PER_WISH`] tags.
pub(crate) async fn add_names(
    conn: &mut sqlx::SqliteConnection,
    id: &str,
    raw: &[String],
) -> ApiResult<()> {
    if raw.len() > PER_WISH {
        return Err(TOO_MANY);
    }
    let mut names: Vec<String> = vec![];
    for raw in raw {
        let name = clean_name(raw)?;
        if !names.iter().any(|known| fold(known) == fold(&name)) {
            names.push(name);
        }
    }
    for name in &names {
        let tag = find_or_create(conn, name, None).await?;
        sqlx::query("INSERT OR IGNORE INTO wish_tag(wish_id,tag_id) VALUES(?,?)")
            .bind(id)
            .bind(tag)
            .execute(&mut *conn)
            .await?;
    }
    let count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM wish_tag WHERE wish_id=?")
        .bind(id)
        .fetch_one(&mut *conn)
        .await?;
    if count as usize > PER_WISH {
        return Err(TOO_MANY);
    }
    Ok(())
}

/// `PATCH /wishlist/{id}/tags` (1.3.0): add tags by name (1.3.1: or existing ones by id) and take tags off by id. Changes, not the whole list, so a page
/// that shows an older state (a tag renamed or deleted elsewhere) never brings back an old name or drops a new one.
pub(crate) async fn change_for_wish(
    State(state): State<Shared>,
    ApiPath(id): ApiPath<String>,
    ApiJson(input): ApiJson<WishTagsInput>,
) -> ApiResult<Json<wishlist::WishlistItem>> {
    if input.remove.len() > TOTAL as usize || input.add_ids.len() > TOTAL as usize {
        return Err(ApiError(StatusCode::BAD_REQUEST, "Zu viele Tags."));
    }
    let mut tx = state.pool.begin_with("BEGIN IMMEDIATE").await?;
    let wished: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM wishlist_item WHERE id=? AND state='wished')",
    )
    .bind(&id)
    .fetch_one(&mut *tx)
    .await?;
    if !wished {
        return Err(ApiError(
            StatusCode::NOT_FOUND,
            "Wunschlisteneintrag nicht gefunden.",
        ));
    }
    sqlx::query(
        "DELETE FROM wish_tag WHERE wish_id=? AND tag_id IN (SELECT value FROM json_each(?))",
    )
    .bind(&id)
    .bind(serde_json::to_string(&input.remove).map_err(|_| crate::internal())?)
    .execute(&mut *tx)
    .await?;
    sqlx::query(
        "INSERT OR IGNORE INTO wish_tag(wish_id,tag_id) SELECT ?, id FROM tag WHERE id IN (SELECT value FROM json_each(?))",
    )
    .bind(&id)
    .bind(serde_json::to_string(&input.add_ids).map_err(|_| crate::internal())?)
    .execute(&mut *tx)
    .await?;
    // Counts the tags given by id too, and refuses more than ten in all.
    add_names(&mut tx, &id, &input.add).await?;
    let item = wishlist::item(&mut *tx, &id).await?;
    tx.commit().await?;
    Ok(Json(item))
}
