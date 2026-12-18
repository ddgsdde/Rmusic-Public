//! Named, account-owned DSP configurations shared by the user's Core devices.
use crate::{auth::Auth, error::{ApiError, ApiResult}, models::Zone, state::AppState};
use axum::{extract::{Path, State}, http::StatusCode, Json};
use rusqlite::{params, OptionalExtension};
use serde::Deserialize;
use serde_json::{json, Value};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Write { name:String, config:Value }

fn from_row(r:&rusqlite::Row<'_>)->rusqlite::Result<Value> {
    let raw=r.get::<_,String>(2)?;
    let config=serde_json::from_str::<Value>(&raw).map_err(|error|
        rusqlite::Error::FromSqlConversionFailure(2,rusqlite::types::Type::Text,Box::new(error)))?;
    Ok(json!({"id":r.get::<_,String>(0)?,"name":r.get::<_,String>(1)?,"config":config,"updated_at":r.get::<_,i64>(3)?}))
}

pub(crate) async fn list(State(s):State<AppState>,a:Auth)->ApiResult<Json<Value>> {
    a.require("library")?;
    Ok(Json(s.db.read(move |c| {
        let mut stmt=c.prepare("SELECT id,name,config,updated_at FROM dsp_presets WHERE user_id=?1 ORDER BY name COLLATE NOCASE,id")?;
        let items=stmt.query_map([a.id],from_row)?.collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(json!({"items":items}))
    }).await?))
}

async fn save(s:AppState,a:Auth,id:String,update:bool,request:Write)->ApiResult<Json<Value>> {
    a.require("library")?;
    let name=request.name.trim().to_owned();
    if name.is_empty() || name.chars().count()>100 || name.chars().any(char::is_control) {
        return Err(ApiError::bad("DSP 预设名称须为 1–100 字"));
    }
    let _impulse_guard=if request.config.get("convolution").is_some_and(|value|!value.is_null()) {
        Some(s.zone_lock.clone().lock_owned().await)
    } else {None};
    let (mut config,_)=crate::zones::validate_dsp(&s,request.config).await?;
    config["preset_name"]=json!(name);
    let value=s.db.run(move |c| {
        let _impulse_guard=_impulse_guard;
        let duplicate=c.query_row("SELECT EXISTS(SELECT 1 FROM dsp_presets WHERE user_id=?1 AND name=?2 AND id<>?3)",
            params![a.id,name,id],|r|r.get::<_,bool>(0))?;
        if duplicate {
            return Ok(Err(ApiError(StatusCode::CONFLICT,"dsp_preset_name".into(),"已有同名 DSP 预设".into())));
        }
        let raw=config.to_string();
        let updated=chrono::Utc::now().timestamp_millis();
        let changed=if update {
            c.execute("UPDATE dsp_presets SET name=?3,config=?4,updated_at=?5 WHERE id=?1 AND user_id=?2",
                params![id,a.id,name,raw,updated])?
        } else {
            c.execute("INSERT INTO dsp_presets(id,user_id,name,config,updated_at) VALUES(?1,?2,?3,?4,?5)",
                params![id,a.id,name,raw,updated])?
        };
        if changed==0 {return Ok(Err(ApiError::missing()));}
        Ok(Ok(json!({"id":id,"name":name,"config":config,"updated_at":updated})))
    }).await??;
    s.emit("dsp_presets",json!({}));
    Ok(Json(value))
}

pub(crate) async fn create(State(s):State<AppState>,a:Auth,Json(request):Json<Write>)->ApiResult<Json<Value>> {
    save(s,a,uuid::Uuid::new_v4().to_string(),false,request).await
}
pub(crate) async fn update(State(s):State<AppState>,a:Auth,Path(id):Path<String>,Json(request):Json<Write>)->ApiResult<Json<Value>> {
    save(s,a,id,true,request).await
}
pub(crate) async fn delete(State(s):State<AppState>,a:Auth,Path(id):Path<String>)->ApiResult<StatusCode> {
    a.require("library")?;
    let change=s.db.run(move |c| Ok(c.execute("DELETE FROM dsp_presets WHERE id=?1 AND user_id=?2",params![id,a.id])?)).await?;
    if change==0 {return Err(ApiError::missing());}
    s.emit("dsp_presets",json!({}));
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Apply { zone_id:String }
pub(crate) async fn apply(State(s):State<AppState>,a:Auth,Path(id):Path<String>,Json(request):Json<Apply>)->ApiResult<Json<Zone>> {
    a.require("library")?;
    a.require("control")?;
    crate::accounts::scope::check(&s,&a,"zone",&request.zone_id).await?;
    let user=a.id.clone();
    let raw=s.db.read(move |c| Ok(c.query_row("SELECT config FROM dsp_presets WHERE id=?1 AND user_id=?2",
        params![id,user],|r|r.get::<_,String>(0)).optional()?)).await?.ok_or_else(ApiError::missing)?;
    let value=serde_json::from_str(&raw).map_err(anyhow::Error::from)?;
    crate::zones::dsp(State(s),a,Path(request.zone_id),Json(value)).await
}
