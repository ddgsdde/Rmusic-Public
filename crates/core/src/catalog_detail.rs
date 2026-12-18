//! Unified entity pages. Names are presentation, never cross-provider identity evidence.
use crate::{auth::Auth,error::{ApiError,ApiResult},models::Track,state::AppState};
use axum::{extract::{Path,Query,State},Json};
use futures_util::{StreamExt,stream};
use rusqlite::{params,OptionalExtension};
use serde::Deserialize;
use serde_json::{json,Value};
use std::collections::BTreeMap;
#[derive(Default,Deserialize)]
pub struct Options {#[serde(default)]pub artist_view:bool,#[serde(default)]pub owned_only:bool,#[serde(default)]pub client_metadata:bool,pub sort:Option<String>,pub platform_sort:Option<String>,pub page:Option<u32>,pub local_page:Option<u32>,pub provider:Option<String>,pub remote:Option<bool>,#[serde(default)]pub refresh:bool}

// Standard identifiers and independently verified performer credits connect platform catalogs.
pub(crate) fn direct_ids(kind:&str)->String {crate::catalog_aliases::direct(kind)}
pub(crate) fn membership(kind:&str)->String {
 let ids=direct_ids(kind);
 let role=if kind=="artist"{"performer"}else{"release"};let entity=if kind=="artist"{"artist"}else{"release"};
 format!("t.id IN ({ids} UNION SELECT b.track_id FROM music_assertions a JOIN music_entities e ON e.id=a.entity_id JOIN music_assertions b ON b.entity_id=e.id WHERE a.track_id=?2 AND e.namespace='musicbrainz' AND e.kind='{entity}' AND a.role='{role}' AND b.role='{role}' AND a.basis IN ('file_tags','manual') AND b.basis IN ('file_tags','manual') AND NOT EXISTS(SELECT 1 FROM music_assertions conflict JOIN music_entities ce ON ce.id=conflict.entity_id WHERE conflict.track_id=b.track_id AND ce.kind=e.kind AND conflict.role=b.role AND ce.namespace='musicbrainz' AND ce.id!=e.id AND (CASE conflict.basis WHEN 'manual' THEN 0 WHEN 'file_tags' THEN 1 ELSE 2 END)<=(CASE b.basis WHEN 'manual' THEN 0 WHEN 'file_tags' THEN 1 ELSE 2 END) AND (?3='' OR ce.title=?3)) AND (?3='' OR e.title=?3) AND NOT EXISTS(SELECT 1 FROM music_assertions x JOIN music_entities ex ON ex.id=x.entity_id WHERE x.track_id=?2 AND x.role='{role}' AND ex.namespace='musicbrainz' AND ex.kind='{entity}' AND ex.id!=e.id AND x.basis IN('manual','file_tags') AND (CASE x.basis WHEN 'manual' THEN 0 ELSE 1 END)<=(CASE a.basis WHEN 'manual' THEN 0 ELSE 1 END) AND (?3='' OR ex.title=?3)){} )",
  if kind=="album" {
   format!(" UNION SELECT peer.track_id FROM ({ids}) root
     JOIN music_assertions seed ON seed.track_id=root.id AND seed.role='release'
     JOIN music_entities e ON e.id=seed.entity_id AND e.kind='release' AND e.namespace='barcode'
     JOIN music_assertions peer ON peer.entity_id=e.id AND peer.role='release'
     WHERE NOT EXISTS(SELECT 1 FROM music_assertions m JOIN music_entities k ON k.id=m.entity_id
        WHERE m.basis='manual' AND m.role='release' AND m.entity_id<>e.id
          AND m.track_id IN(seed.track_id,peer.track_id) AND k.namespace='barcode')")
  } else { " UNION SELECT track_id FROM track_artists WHERE artist_id IN (SELECT value FROM json_each(?4))".to_owned() })
}

fn album_preview<'a>(previews:&'a [Track],id:&str)->Option<&'a Track> {
 let matching=||previews.iter().filter(|t|crate::artist_credits::release_key(&t.source,&t.provider_data).as_deref()==Some(id));
 matching().find(|t|crate::music_identity::barcode(&t.provider_data).is_some()).or_else(||matching().next())
}

async fn owned_album_page(s:&AppState,seed:&Track,visible:&str,order:&str,limit:u32,page:u32)->ApiResult<(Vec<Track>,i64)> {
 let seed=seed.clone();let visible=visible.to_owned();let order=order.to_owned();
 Ok(s.db.read(move|c| {
  let page_for=|identity:&str,member:&str| -> anyhow::Result<(Vec<Track>,i64)> {
   let sql=format!("FROM tracks t WHERE {visible} AND {member}");
   let total=c.query_row(&format!("SELECT COUNT(*) {sql}"),[identity],|r|r.get::<_,i64>(0))?;
   let rows=c.prepare(&format!("SELECT t.* {sql} ORDER BY {order} LIMIT {limit} OFFSET ?2"))?
    .query_map(params![identity,(page-1)*limit],Track::from_row)?.collect::<rusqlite::Result<Vec<_>>>()?;
   Ok((rows,total))
  };
  if let Some(barcode)=crate::music_identity::barcode(&seed.provider_data) {
   let result=page_for(&barcode,"t.id IN (SELECT a.track_id FROM music_assertions a
        JOIN music_entities e ON e.id=a.entity_id WHERE e.kind='release' AND e.namespace='barcode' AND e.external_id=?1 AND a.role='release'
        AND NOT EXISTS(SELECT 1 FROM music_assertions other JOIN music_entities x ON x.id=other.entity_id
          WHERE other.track_id=a.track_id AND other.role='release' AND other.basis='manual' AND x.namespace='barcode' AND x.id<>e.id))")?;
   if result.1>0{return Ok(result);}
  }
  // A local release without a barcode can still be anchored by the same edition of a track.
  if !crate::library_query::known_album(&seed.album) || seed.source=="local" {return Ok((vec![],0));}
  let artist=if seed.album_artist.trim().is_empty(){&seed.artist}else{&seed.album_artist};
  let album=crate::auth::hash(&format!("local\0{artist}\0{}",seed.album));
  let candidates=c.prepare(&format!("SELECT t.* FROM tracks t WHERE t.album_id=?1 AND t.title=?2 AND {visible}"))?
   .query_map(params![album,seed.title],Track::from_row)?.collect::<rusqlite::Result<Vec<_>>>()?;
  let contradicts=|a:Option<String>, b:Option<String>| a.zip(b).is_some_and(|(a,b)|a!=b);
  let same=candidates.iter().filter(|t|crate::related_catalog::same_edition(t,&seed)
   && !contradicts(crate::music_identity::barcode(&t.provider_data),crate::music_identity::barcode(&seed.provider_data))
   && !contradicts(crate::music_identity::isrc(&t.provider_data),crate::music_identity::isrc(&seed.provider_data))).count();
  if same==1 {page_for(&album,"t.album_id=?1")}else{Ok((vec![],0))}
 }).await?)
}
pub async fn detail(State(s):State<AppState>,a:Auth,Path((kind,id)):Path<(String,String)>,Query(q):Query<Options>)->ApiResult<Json<Value>> {
 detail_inner(s,a,kind,id,q,false).await
}

pub(crate) async fn artist_queue_page(
 s: &AppState, a: Auth, id: String, provider: String, sort: Option<String>, page: u32,
) -> ApiResult<Value> {
 let Json(value) = detail_inner(s.clone(), a, "artist".into(), id, Options {
  artist_view: true, provider: Some(provider), page: Some(page), platform_sort: sort,
  ..Options::default()
 }, true).await?;
 Ok(value)
}

async fn detail_inner(s:AppState,a:Auth,kind:String,id:String,q:Options,queue_only:bool)->ApiResult<Json<Value>> {
 a.require("read")?;
 let order=crate::accounts::scope::stats_sql(&crate::library_query::order(q.sort.as_deref(),false,"t.disc_number,t.track_number,t.title")?);
 let permission=crate::accounts::scope::predicate("t");let preferred=if a.role=="external"{"1"}else{crate::library::PREFERRED_COPY};
 let page=q.page.unwrap_or(1);let local_page=q.local_page.unwrap_or(1);
 let local_size=if kind=="album"{100}else{50};
 if !["artist","album"].contains(&kind.as_str())||id.len()>256||page==0||page>100000||local_page==0||local_page>100000{return Err(ApiError::bad("资料分类或页码无效"));}
 let id=if kind=="artist"{crate::artist_credits::canonical(&s,id).await?}else{id};
 if kind=="album"&&!id.starts_with("release:") {
  let identity=id.clone();let visible=crate::accounts::scope::predicate("t");
  let variants=s.db.read(move|c|Ok(c.query_row(&format!("SELECT COUNT(DISTINCT t.release_id) FROM tracks t WHERE t.album_id=?1 AND {visible}"),[identity],|r|r.get::<_,i64>(0))?)).await?;
  if variants>1{return Err(ApiError::bad("此同名专辑包含不同发行版本，请从对应歌曲的专辑名称进入。"));}
 }
 if kind=="album" && q.remote!=Some(false) {crate::artist_albums::ensure_release(&s,&id,page,q.refresh).await?;}
 let local_collection = q.owned_only || (q.artist_view && kind=="artist");
 let owned = if local_collection { crate::library_storage::predicate("owned")? } else { "1".into() };
 let album_visibility=format!("t.available=1 AND {owned} AND {permission} AND {} AND {preferred}",crate::library::COLLECTION_VISIBILITY);
 let browse_order=order.clone();
 let k=kind.clone();let identity=id.clone();
 let found=s.db.read(move|c|{
  let _=crate::catalog_aliases::component(c,&k,&identity)?;
  let direct=format!("t.id IN ({})",direct_ids(&k));
  let seed=c.query_row(&format!("SELECT t.* FROM tracks t WHERE {direct} AND {permission} ORDER BY (t.source='local'),t.available DESC,t.id LIMIT 1"),[&identity],Track::from_row).optional()?;
  let Some(seed)=seed else{return Ok(None);};
  let name=if k=="artist"{c.query_row("SELECT name FROM track_artists WHERE artist_id=?1 ORDER BY name LIMIT 1",params![identity],|r|r.get::<_,String>(0))?}else{if seed.album.trim().is_empty(){"未提供专辑信息".into()}else{seed.album.clone()}};
  let artist_peers = if k == "artist" && preferred != "1" {
    crate::catalog_aliases::verified_performer_ids(c, &identity, &name)?
  } else { "[]".into() };
  let (extra, offset) = if k == "artist" { (Some(&artist_peers), "?5") } else { (None, "?4") };
  let condition=format!("({}) AND {permission}",membership(&k));
  let visible=format!("{condition} AND t.available=1 AND {owned} AND {} AND {}",crate::library::COLLECTION_VISIBILITY,preferred);
  let mut args = vec![rusqlite::types::Value::from(identity.clone()), seed.id.clone().into(), name.clone().into()];
  if let Some(extra) = extra { args.push(extra.clone().into()); }
  let anchors=c.prepare(&format!("WITH anchors AS (SELECT MIN(t.id) AS id FROM tracks t WHERE {condition} GROUP BY t.source ORDER BY t.source LIMIT 16) SELECT t.* FROM anchors JOIN tracks t ON t.id=anchors.id"))?
      .query_map(rusqlite::params_from_iter(args.iter()), Track::from_row)?.collect::<rusqlite::Result<Vec<_>>>()?;
  if queue_only { return Ok(Some((seed,name,vec![],0,anchors))); }
  let total=c.query_row(&format!("SELECT COUNT(*) FROM tracks t WHERE {visible}"),rusqlite::params_from_iter(args.iter()),|r|r.get::<_,i64>(0))?;
  args.push(i64::from((local_page-1)*local_size).into());
  let local=c.prepare(&format!("SELECT t.* FROM tracks t WHERE {visible} ORDER BY {order} LIMIT {local_size} OFFSET {offset}"))?
      .query_map(rusqlite::params_from_iter(args.iter()),Track::from_row)?.collect::<rusqlite::Result<Vec<_>>>()?;
  Ok(Some((seed,name,local,total,anchors)))
 }).await?;
 let mut previews = crate::catalog_preview::entity(&s, &kind, &id, found.as_ref().map(|entry| &entry.0)).await?;
 if q.owned_only && q.remote!=Some(false) && kind=="album" && found.is_none() {
  if let Some(seed)=album_preview(&previews,&id).filter(|t|crate::music_identity::barcode(&t.provider_data).is_some()) {
   previews=crate::catalog_preview::entity(&s,&kind,&id,Some(seed)).await?;
  }
 }
 let (seed,name,mut local,mut total,mut anchors)=match found {Some(value)=>value,None=>{
  let reference=if kind=="album"{album_preview(&previews,&id).or_else(||previews.first())}else{previews.first()};
  if let Some(seed) = reference {
   let name = if kind == "album" { seed.album.clone() } else {
     crate::artist_credits::credits(&seed.source,&seed.artist,&seed.provider_data).into_iter()
       .find(|credit| credit.id == id).map(|credit| credit.name).unwrap_or_else(|| seed.artist.clone())
   };
   let (local,total) = if q.owned_only && kind=="album" && a.role!="external" {
    owned_album_page(&s,seed,&album_visibility,&browse_order,local_size,local_page).await?
   }else{(vec![],0)};
   let anchors=local.iter().find(|track|track.source=="local").cloned().into_iter().collect();
   (seed.clone(), name, local, total, anchors)
  } else {
   if kind=="album" {if let Some(mut value)=crate::artist_albums::empty_release(&s,&id).await? {if q.remote==Some(false){value["platforms"]=json!([]);}return Ok(Json(value));}}
   return Err(ApiError::missing());
  }
 }};
 if !anchors.iter().any(|entry|entry.source==seed.source) { anchors.push(seed.clone()); }
 for track in &previews {
  if !anchors.iter().any(|entry| entry.source == track.source) { anchors.push(track.clone()); }
 }
 let mut lookup_after_platform=q.owned_only&&kind=="album"&&a.role!="external"&&id.starts_with("release:")&&total==0;
 let mut providers=if q.remote==Some(false){vec![]}else{crate::connectors::ordered_metadata_providers(&s).await.into_iter().filter(|provider|crate::accounts::scope::online_allowed(provider)).collect::<Vec<_>>()};
 if q.remote!=Some(false) && q.provider.as_ref().is_some_and(|p|!p.is_empty()&&!providers.contains(p)){return Err(ApiError::bad("资料平台未启用"));}
 if local_collection {
  providers.retain(|provider| q.provider.as_ref().is_none_or(|requested| requested.is_empty() || provider == requested));
 }
 let alias_ids={let kind=kind.clone();let id=id.clone();s.db.read(move|c|crate::catalog_aliases::component(c,&kind,&id)).await?};
 let delegated=if q.client_metadata{crate::catalog_cache::profile(&s,&kind,&id).await?["profile"].clone()}else{json!({})};
 let mut offers=json!({});
 let mut profile=json!({"name":name});let mut provenance=BTreeMap::<String,String>::new();let mut platforms=vec![];
 let parallel=if q.artist_view && kind=="artist" {4}else{1};
 let requests=providers.into_iter().take(16).map(|provider|{
  let (s,q,kind,id,name,alias_ids,anchors,seed,delegated)=(&s,&q,&kind,&id,&name,&alias_ids,&anchors,&seed,&delegated);
  async move {
  let public_profile=crate::client_metadata::delegated_profile(delegated,&provider);
  let candidate=anchors.iter().find(|t|t.source==provider).or_else(||if seed.source=="local"||(q.artist_view&&kind=="artist"){Some(seed)}else if q.owned_only&&kind=="album"{anchors.iter().find(|t|t.source=="local")}else{None});
  let candidate=candidate?;
  // Related-catalog performs strict recording and entity checks before any indexing.
  let artist=if kind=="artist"&&candidate.source==provider {alias_ids.iter().find_map(|alias|{let credits=crate::artist_credits::credits(&candidate.source,&candidate.artist,&candidate.provider_data);credits.iter().find(|v|&v.id==alias).and_then(|v|provider_artist(candidate,alias,&v.name))}).or_else(||provider_artist(candidate,&id,&name))}else{None};
  let manifest=crate::connectors::manifest(&s,&provider).await.unwrap_or(Value::Null);
  let artist_sorts=crate::related_catalog::artist_sorts(&manifest,"tracks");
  let sort=q.platform_sort.as_ref().filter(|sort|kind!="artist"||artist_sorts.contains(&sort.as_str())).cloned();
  let opts=crate::related_catalog::Options {platform_tracks:local_collection,kind:Some(kind.clone()),page:Some(if q.provider.as_ref().is_none_or(|p|p.is_empty()||p==&provider){page}else{1}),artist_name:if kind=="artist"&&artist.is_none(){Some(name.clone())}else{None},artist_id:artist,refresh:q.refresh,sort,skip_profile:q.artist_view||(q.client_metadata&&public_profile.is_object())};
  let value=if q.artist_view && kind=="artist" {crate::related_catalog::browse_provider_page(s,candidate.clone(),&provider,opts).await}else{platform_page(s,candidate.clone(),&provider,opts).await};
  Some((provider,public_profile,candidate,manifest,artist_sorts,value))
  }
 });
 let mut requests=stream::iter(requests).buffered(parallel);
 while let Some(entry)=requests.next().await {
  let Some((provider,public_profile,candidate,manifest,artist_sorts,value))=entry else{continue;};
  if queue_only { return value.map(Json); }
  match value {
   Ok(mut value) if value["matched"]==true=>{
    if lookup_after_platform && provider==seed.source {
     // Browse cards may omit the edition identifiers that are present in the loaded album.
     if let Some(entry)=value["items"].as_array().and_then(|items|items.iter().find(|item|crate::music_identity::barcode(&item["provider_data"]).is_some())) {
      let release:Track=serde_json::from_value(entry.clone()).map_err(anyhow::Error::from)?;
      (local,total)=owned_album_page(&s,&release,&album_visibility,&browse_order,local_size,local_page).await?;
      lookup_after_platform=false;
     }
    }
    if q.artist_view && kind=="artist" { value["sorts"]=json!(artist_sorts); }
    if q.client_metadata&&public_profile.is_object() {value["profile"]=public_profile;}
    if q.refresh {if let Some(url)=value["profile"]["image_url"].as_str().filter(|s|s.starts_with("https://")) {
      let url=url.to_owned();let key=crate::auth::hash(&url);let _=s.db.run({let url=url.clone();move|c|{crate::media_assets::register(c,&url)?;Ok(())}}).await;
      let _=crate::media_assets::get(State(s.clone()),a.clone(),Path(key),Query(crate::media_assets::Options{refresh:true}),axum::http::HeaderMap::new()).await;
    }}
    if let Some(fields)=value["profile"].as_object(){for(field,v)in fields{if crate::catalog_cache::FIELDS.contains(&field.as_str()){if let Some(text)=v.as_str().filter(|v|!v.trim().is_empty()){let short:String=text.chars().take(8000).collect();if offers.get(field).is_none(){offers[field]=json!([]);}offers[field].as_array_mut().unwrap().push(json!({"source":provider,"value":short,"truncated":text.chars().count()>8000,"basis":value["identity_basis"]}));}}}}
    merge_profile(&mut profile,&mut provenance,&value["profile"],&provider);
    platforms.push(json!({"source":provider,"name":manifest["name"],"page":value["page"],"total":value["total"],"items":value["items"],"next_page":value["next_page"],"collection":value["collection"],"notice":value["notice"],"profile":value["profile"],"sorts":value["sorts"],"sort":value["sort"],"identity_basis":value["identity_basis"]}));
   },
   Ok(value) if !local_collection || candidate.source==provider || q.provider.as_ref().is_some_and(|p|p==&provider)=>{
    platforms.push(json!({"source":provider,"name":manifest["name"],"items":[],"notice":value["notice"]}));
   },
   Err(error) if !local_collection || candidate.source==provider || q.provider.as_ref().is_some_and(|p|p==&provider)=>{
    platforms.push(json!({"source":provider,"name":manifest["name"],"items":[],"notice":error.2}));
   }
   _=>{}
  }
 }
 if queue_only { return Err(ApiError::missing()); }
 if q.remote != Some(false) {
  let mut groups = BTreeMap::<String, Vec<&Track>>::new();
  for track in &previews { if !local_collection || q.provider.as_ref().is_none_or(|p|p.is_empty()||p==&track.source) { groups.entry(track.source.clone()).or_default().push(track); } }
  for (source, tracks) in groups {
   if let Some(platform) = platforms.iter_mut().find(|entry| entry["source"] == source) {
    if platform["items"].as_array().is_some_and(|items| items.is_empty())
       && (!local_collection || platform["collection"].is_null()) {
     platform["items"] = json!(tracks);
     if local_collection {
      platform["total"] = Value::Null;
      if platform["notice"].as_str().is_none_or(str::is_empty) {
       platform["notice"] = json!("平台目录暂不可用，当前显示已读取的曲目");
      }
     } else { platform["total"] = json!(tracks.len()); }
    }
   } else {
    let mut preview = json!({"source":source,"items":tracks,"page":1});
    if local_collection { preview["notice"] = json!("平台目录暂不可用，当前显示已读取的曲目"); }
    else { preview["total"] = json!(tracks.len()); }
    platforms.push(preview);
   }
  }
 }
 if !q.artist_view && !platforms.is_empty(){profile["_alias_members"]=json!(alias_ids);profile["_provenance"]=json!(provenance);profile["_alternatives"]=offers;crate::catalog_cache::save_preview(&s,&kind,&id,profile.clone()).await?;}
 let saved=crate::catalog_cache::profile(&s,&kind,&id).await?;
 if saved["profile"].as_object().is_some_and(|v|!v.is_empty()){profile=saved["profile"].clone();profile["name"]=json!(name);}
 if kind=="artist" && a.role!="external" && crate::artist_profiles::FIELDS.iter().any(|&field|profile.get(field).is_none()) {
  let card=crate::artist_profiles::library_card(&s,&alias_ids).await?;
  for &field in crate::artist_profiles::FIELDS {
   if profile.get(field).is_none() {
    if let Some(value)=card.get(field) {profile[field]=value.clone();}
   }
  }
 }
 if kind=="artist" && profile.get("image_url").is_none() && saved["manual"].get("image_url").is_none() {
  let mut cards=json!([{"id":id}]);
  crate::artist_profiles::link_missing(&s,&mut cards,"image_url").await;
  if let Some(url)=cards[0].get("image_url"){profile["image_url"]=url.clone();}
 }
 let mut local=serde_json::to_value(local).map_err(anyhow::Error::from)?;
 if local_collection {
  if let Some(items)=local.as_array_mut(){for item in items {item["provider_data"]["catalog_location"]=json!("local");}}
 }
 local=s.db.read(move|c|{crate::catalog_order::decorate(c,&mut local)?;Ok(local)}).await?;
 Ok(Json(json!({"id":id,"kind":kind,"name":name,"anchor":seed,"profile":profile,"profile_revision":saved["revision"],"manual_fields":saved["manual"],"metadata_updated_at":saved["updated_at"],"provenance":saved["provenance"],"field_sources":saved["field_sources"],"local":{"items":local,"total":total,"page":local_page,"next_page":if i64::from(local_page)*i64::from(local_size)<total{Some(local_page+1)}else{None}},"platforms":platforms,"page":page})))
}

// Entity album pages combine two bounded adapter pages into a 100-track view.
async fn platform_page(s:&AppState,seed:Track,provider:&str,mut q:crate::related_catalog::Options)->ApiResult<Value>{
 if q.kind.as_deref()!=Some("album"){return crate::related_catalog::browse_provider(s,seed,provider,q).await;}
 let page=q.page.unwrap_or(1);q.page=Some((page-1)*2+1);
 let mut value=crate::related_catalog::browse_provider(s,seed.clone(),provider,q.clone()).await?;
 if let Some(next)=value["next_page"].as_u64(){
  q.page=Some(next as u32);
  let second=crate::related_catalog::browse_provider(s,seed,provider,q).await?;
  if let Some(items)=second["items"].as_array(){value["items"].as_array_mut().unwrap().extend(items.iter().cloned());}
  value["next_page"]=if second["next_page"].is_number(){json!(page+1)}else{Value::Null};
 }
 value["page"]=json!(page);Ok(value)
}
pub(crate) fn provider_artist(t:&Track,id:&str,name:&str)->Option<String>{
 let credits=crate::artist_credits::credits(&t.source,&t.artist,&t.provider_data);
 let person=credits.iter().find(|c|c.id==id).or_else(||credits.iter().find(|c|c.name==name)).or_else(||if credits.len()==1{credits.first()}else{None})?;
 // Membership already established entity identity. A single credit also permits a verified alias; multiple unmatched credits stay unresolved.
 let data=&t.provider_data;
 if let Some(rows)=data["artist_credits"].as_array(){if let Some(v)=rows.iter().find(|v|v["name"].as_str()==Some(&person.name)){return v["id"].as_str().map(str::to_owned);}}
 if let Some(ids)=data["artist_ids"].as_array(){let names:Vec<_>=t.artist.split(" / ").collect();if ids.len()==names.len(){if let Some(i)=names.iter().position(|n|*n==person.name){return ids[i].as_str().map(str::to_owned);}}}
 let metadata=&data["provider_metadata"];
 let (source,recording)=crate::artist_credits::recording_origin(t);
 if metadata["matched"]!=true || metadata["source"]!=source || metadata["track"]["id"]!=recording {return None;}
 let people=metadata["artists"].as_array()?;
 people.iter().find(|credit|credit["name"].as_str()==Some(&person.name))
     .or_else(||if credits.len()==1 && people.len()==1 {people.first()}else{None})?
     ["id"].as_str().filter(|id|!id.is_empty()).map(str::to_owned)
}
fn merge_profile(target:&mut Value,provenance:&mut BTreeMap<String,String>,incoming:&Value,provider:&str){
 if let Some(fields)=incoming.as_object(){for(key,value)in fields{if ["name","id","source"].contains(&key.as_str()){continue;}
 let Some(text)=value.as_str().filter(|s|!s.trim().is_empty()&&s.len()<=80000) else{continue;};
 if ["image_url","url"].contains(&key.as_str())&&(!text.starts_with("https://")||text.len()>2048){continue;}
 if target.get(key).is_none_or(|v|v.is_null()||v.as_str().is_some_and(|s|s.is_empty())){target[key]=value.clone();provenance.insert(key.clone(),provider.into());}
 }}
}
#[cfg(test)]mod tests{use super::*;
 #[test]fn confirmed_entity_alias_selects_only_a_single_provider_credit(){
 let make=|artist:&str,data:Value|Track{id:"second:song".into(),title:"Song".into(),artist:artist.into(),album:"Album".into(),album_artist:artist.into(),duration:100.,track_number:1,disc_number:1,source:"second".into(),format:"unknown".into(),sample_rate:0,bit_depth:0,channels:2,bitrate:0,cover_url:None,recording_id:"rec".into(),available:true,created_at:0,integrated_lufs:None,provider_data:data};
 let alias=make("이지은",json!({"artist_credits":[{"id":"second-iu","name":"이지은"}]}));assert_eq!(provider_artist(&alias,"first-iu","IU"),Some("second-iu".into()));
 let duet=make("이지은 / Other",json!({"artist_credits":[{"id":"second-iu","name":"이지은"},{"id":"other","name":"Other"}]}));assert_eq!(provider_artist(&duet,"first-iu","IU"),None);
 }
 #[test]fn preferred_profile_fills_only_missing_fields(){let mut target=json!({"name":"Artist"});let mut sources=BTreeMap::new();merge_profile(&mut target,&mut sources,&json!({"description":"preferred","genre":"","image_url":"https://first"}),"first");merge_profile(&mut target,&mut sources,&json!({"description":"other","genre":"Pop","id":"foreign","company":{"bad":"object"},"url":"javascript:bad"}),"second");assert_eq!(target["description"],"preferred");assert_eq!(target["genre"],"Pop");assert!(target.get("id").is_none());assert!(target.get("company").is_none());assert!(target.get("url").is_none());assert_eq!(sources["genre"],"second");}
}
