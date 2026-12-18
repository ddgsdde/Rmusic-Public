use crate::{artwork_files, artwork_images, auth::Auth, error::ApiResult, state::AppState};
use axum::{
    body::Bytes,
    extract::State,
    http::{header::*, HeaderMap, StatusCode},
    response::{IntoResponse, Response},
};
use rusqlite::OptionalExtension;

// Public by design. Do not expose general Core settings or media through this route.
pub async fn get(State(s): State<AppState>, headers: HeaderMap) -> ApiResult<Response> {
    let current = headers
        .get(IF_NONE_MATCH)
        .and_then(|v| v.to_str().ok())
        .map(str::to_owned);
    let art = s.db.read(move |c| Ok(c.query_row("SELECT digest, CASE WHEN digest=?1 THEN NULL ELSE data END FROM login_art WHERE id=1", [current], |r| Ok((r.get::<_,String>(0)?,r.get::<_,Option<Vec<u8>>>(1)?))).optional()?)).await?;
    let Some((etag, data)) = art else {
        return Ok((StatusCode::NO_CONTENT, [(CACHE_CONTROL, "no-store")]).into_response());
    };
    let headers = [
        (CACHE_CONTROL, "no-cache"),
        (ETAG, &etag),
        (CONTENT_TYPE, "image/png"),
        (X_CONTENT_TYPE_OPTIONS, "nosniff"),
    ];
    Ok(match data {
        Some(bytes) => (headers, bytes).into_response(),
        None => (StatusCode::NOT_MODIFIED, headers).into_response(),
    })
}

pub async fn put(State(s): State<AppState>, a: Auth, body: Bytes) -> ApiResult<StatusCode> {
    a.require("admin")?;
    let data = artwork_images::login_picture(body.to_vec()).await?;
    let digest = format!("\"{}\"", artwork_files::content_id(&data));
    s.db.run(move |c| {
        c.execute(
            "INSERT OR REPLACE INTO login_art VALUES(1,?1,?2)",
            rusqlite::params![digest, data],
        )?;
        Ok(())
    })
    .await?;
    Ok(StatusCode::NO_CONTENT)
}

pub async fn reset(State(s): State<AppState>, a: Auth) -> ApiResult<StatusCode> {
    a.require("admin")?;
    s.db.run(|c| {
        c.execute("DELETE FROM login_art", [])?;
        Ok(())
    })
    .await?;
    Ok(StatusCode::NO_CONTENT)
}
