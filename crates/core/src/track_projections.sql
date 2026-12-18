-- Raw imports and metadata writers may omit projections. The normal upsert
-- supplies them directly, so these triggers write only when values differ.
CREATE TRIGGER IF NOT EXISTS tracks_project_provider_insert AFTER INSERT ON tracks
WHEN NEW.provider_data<>'{}' BEGIN
    UPDATE tracks SET
        release_id=NULLIF(json_extract(data,'$.release_id'),''),
        release_date=COALESCE(NULLIF(json_extract(data,'$.release_date'),''),NULLIF(json_extract(data,'$.provider_metadata.background.release_date'),''),''),
        cached_from_track_id=json_extract(data,'$.cached_from.track_id'),
        cached_from_source=json_extract(data,'$.cached_from.source'),
        cached_from_cache_id=json_extract(data,'$.cached_from.cache_id'),
        cached_from_present=json_type(data,'$.cached_from') IS NOT NULL,
        cached_from_cache_id_present=json_type(data,'$.cached_from.cache_id') IS NOT NULL,
        catalog_browse_only=json_extract(data,'$.catalog_browse_only') IS 1
    FROM (SELECT CASE WHEN json_valid(NEW.provider_data) THEN NEW.provider_data ELSE '{}' END AS data)
    WHERE rowid=NEW.rowid AND (
        NEW.release_id IS NOT NULLIF(json_extract(data,'$.release_id'),'')
        OR NEW.release_date IS NOT COALESCE(NULLIF(json_extract(data,'$.release_date'),''),NULLIF(json_extract(data,'$.provider_metadata.background.release_date'),''),'')
        OR NEW.cached_from_track_id IS NOT json_extract(data,'$.cached_from.track_id')
        OR NEW.cached_from_source IS NOT json_extract(data,'$.cached_from.source')
        OR NEW.cached_from_cache_id IS NOT json_extract(data,'$.cached_from.cache_id')
        OR NEW.cached_from_present IS NOT (json_type(data,'$.cached_from') IS NOT NULL)
        OR NEW.cached_from_cache_id_present IS NOT (json_type(data,'$.cached_from.cache_id') IS NOT NULL)
        OR NEW.catalog_browse_only IS NOT (json_extract(data,'$.catalog_browse_only') IS 1)
    );
END;
CREATE TRIGGER IF NOT EXISTS tracks_project_provider_update AFTER UPDATE OF provider_data ON tracks
WHEN NEW.provider_data<>'{}' OR OLD.provider_data<>'{}' BEGIN
    UPDATE tracks SET
        release_id=NULLIF(json_extract(data,'$.release_id'),''),
        release_date=COALESCE(NULLIF(json_extract(data,'$.release_date'),''),NULLIF(json_extract(data,'$.provider_metadata.background.release_date'),''),''),
        cached_from_track_id=json_extract(data,'$.cached_from.track_id'),
        cached_from_source=json_extract(data,'$.cached_from.source'),
        cached_from_cache_id=json_extract(data,'$.cached_from.cache_id'),
        cached_from_present=json_type(data,'$.cached_from') IS NOT NULL,
        cached_from_cache_id_present=json_type(data,'$.cached_from.cache_id') IS NOT NULL,
        catalog_browse_only=json_extract(data,'$.catalog_browse_only') IS 1
    FROM (SELECT CASE WHEN json_valid(NEW.provider_data) THEN NEW.provider_data ELSE '{}' END AS data)
    WHERE rowid=NEW.rowid AND (
        NEW.release_id IS NOT NULLIF(json_extract(data,'$.release_id'),'')
        OR NEW.release_date IS NOT COALESCE(NULLIF(json_extract(data,'$.release_date'),''),NULLIF(json_extract(data,'$.provider_metadata.background.release_date'),''),'')
        OR NEW.cached_from_track_id IS NOT json_extract(data,'$.cached_from.track_id')
        OR NEW.cached_from_source IS NOT json_extract(data,'$.cached_from.source')
        OR NEW.cached_from_cache_id IS NOT json_extract(data,'$.cached_from.cache_id')
        OR NEW.cached_from_present IS NOT (json_type(data,'$.cached_from') IS NOT NULL)
        OR NEW.cached_from_cache_id_present IS NOT (json_type(data,'$.cached_from.cache_id') IS NOT NULL)
        OR NEW.catalog_browse_only IS NOT (json_extract(data,'$.catalog_browse_only') IS 1)
    );
END;
