//! The integration runs inside Home Assistant. Bundle only reviewed files, never live configuration.
use crate::{auth::Auth, error::ApiResult, state::AppState};
use axum::{extract::State, http::header, response::IntoResponse, Json};
use serde_json::{json, Value};
use std::io::{Cursor, Write};

macro_rules! component {
    ($name:literal) => {
        (
            $name,
            include_bytes!(concat!(
                "../../../integrations/home_assistant/custom_components/rmusic/",
                $name
            ))
            .as_slice(),
        )
    };
}

pub async fn connection(State(s): State<AppState>, a: Auth) -> ApiResult<Json<Value>> {
    a.require("read")?;
    a.require("control")?;
    Ok(Json(
        json!({"core_id": s.core_id.as_str(), "name": s.setting("name", json!("R-Music")).await}),
    ))
}

fn package() -> anyhow::Result<Vec<u8>> {
    let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for (file, bytes) in [
        component!("__init__.py"),
        component!("api.py"),
        component!("config_flow.py"),
        component!("const.py"),
        component!("coordinator.py"),
        component!("media_player.py"),
        component!("manifest.json"),
        component!("strings.json"),
        component!("translations/zh-Hans.json"),
        (
            "LICENSE",
            include_bytes!("../../../integrations/home_assistant/LICENSE").as_slice(),
        ),
    ] {
        zip.start_file(
            format!("custom_components/rmusic/{file}"),
            zip::write::SimpleFileOptions::default(),
        )?;
        zip.write_all(bytes)?;
    }
    Ok(zip.finish()?.into_inner())
}

pub async fn download(a: Auth) -> ApiResult<impl IntoResponse> {
    a.require("admin")?;
    Ok((
        [
            (header::CONTENT_TYPE, "application/zip"),
            (
                header::CONTENT_DISPOSITION,
                "attachment; filename=rmusic-home-assistant.zip",
            ),
        ],
        package()?,
    ))
}
