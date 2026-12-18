//! Optional introspection augments API v1 without calling authenticated platform APIs.
use anyhow::{ensure, Result};
use serde_json::Value;
const SOURCE_METHODS: &str = include_str!("plugin_assets/source_methods.json");
const AUTH_MODES: &[&str] = &["qr_login", "token", "credential_form", "server_password", "oauth_url"];

pub(crate) fn authenticated_catalog(manifest: &Value) -> bool {
    manifest["capabilities"].as_array()
        .is_some_and(|items| items.iter().any(|value| value == "authenticated_catalog_v1"))
}

pub(crate) fn login_parameters(manifest: &Value, mut input: Value) -> crate::error::ApiResult<Value> {
    use crate::error::ApiError;
    let params = input.as_object_mut().ok_or_else(|| ApiError::bad("登录参数须为 JSON 对象"))?;
    let requested = params.get("type").map(|value| value.as_str()
        .ok_or_else(|| ApiError::bad("登录方式须为字符串"))).transpose()?;
    if let Some(options) = manifest["authentication"].as_array() {
        let option = match requested {
            Some(id) => options.iter().find(|item| item["id"] == id),
            None => options.first(),
        }.ok_or_else(|| ApiError::bad("此音源未声明该登录方式"))?;
        let id = option["id"].as_str().unwrap_or("");
        let definitions = option["fields"].as_array().map(Vec::as_slice).unwrap_or(&[]);
        let credentials = params.get("credentials").and_then(Value::as_object);
        if params.keys().any(|key| !matches!(key.as_str(), "type" | "credentials"))
            || params.get("credentials").is_some() && credentials.is_none()
            || credentials.is_some_and(|values| values.keys().any(|name| !definitions.iter().any(|def| def["id"] == name.as_str())))
            || definitions.iter().any(|def| {
                let value = credentials.and_then(|values| values.get(def["id"].as_str().unwrap_or("")));
                match value {
                    None => def["required"] != false,
                    Some(value) => value.as_str().is_none_or(|v| v.len() > 4096 || (def["required"] != false && v.trim().is_empty())),
                }
            })
        {
            return Err(ApiError::bad("请填写音源所需的登录资料"));
        }
        params.insert("type".into(), Value::String(id.into()));
    } else if requested.is_some_and(|id| !manifest["login_types"].as_array()
        .is_some_and(|types| types.iter().any(|value| value == id)))
    {
        return Err(ApiError::bad("此音源未声明该登录方式"));
    }
    Ok(input)
}

pub fn validate_manifest(value: &Value) -> Result<()> {
    if value.get("capabilities").is_none() {
        return Ok(());
    }
    let capabilities = value["capabilities"]
        .as_array()
        .ok_or_else(|| anyhow::anyhow!("音源须声明能力列表"))?;
    ensure!(capabilities.len() <= 64, "音源能力过多");
    let mut seen = std::collections::HashSet::new();
    for c in capabilities {
        let c = c
            .as_str()
            .ok_or_else(|| anyhow::anyhow!("音源能力须为字符串"))?;
        ensure!(
            crate::connectors::valid_id(c) && seen.insert(c),
            "音源能力无效或重复"
        );
    }
    if value["kind"] == "extension" {
        let bindings: Vec<(&str, &str)> = serde_json::from_str(SOURCE_METHODS)?;
        ensure!(!bindings.iter().any(|(name, _)| seen.contains(name)), "扩展不能声明音源方法");
        return Ok(());
    }
    if let Some(auth) = value.get("authentication") {
        let options = auth.as_array().ok_or_else(|| anyhow::anyhow!("认证方式须为列表"))?;
        let mut seen = std::collections::HashSet::new();
        ensure!(!options.is_empty() && options.len() <= 16, "认证方式数量无效");
        for option in options {
            let id = option["id"].as_str().unwrap_or("");
            let mode = option["mode"].as_str().unwrap_or("");
            ensure!(crate::connectors::valid_id(id) && seen.insert(id) && AUTH_MODES.contains(&mode), "认证方式无效或重复");
            let fields = option["fields"].as_array().map(Vec::as_slice).unwrap_or(&[]);
            ensure!(fields.len() <= 16 && (!matches!(mode,"token"|"credential_form"|"server_password") || !fields.is_empty()), "认证输入字段无效");
            let mut names = std::collections::HashSet::new();
            for field in fields {
                let name = field["id"].as_str().unwrap_or("");
                ensure!(crate::connectors::valid_id(name) && names.insert(name)
                    && matches!(field["kind"].as_str(), Some("text" | "secret" | "url")), "认证输入字段无效或重复");
            }
        }
    }
    if let Some(options) = value["quality_options"].as_array() {
        ensure!(options.len() <= 32, "音质选项过多");
        let mut seen = std::collections::HashSet::new();
        for option in options {
            let id = option["id"].as_str().unwrap_or("");
            ensure!(
                crate::connectors::valid_id(id) && seen.insert(id),
                "音质ID无效或重复"
            );
        }
    }
    if value.get("original_download_concurrency").is_some() {
        ensure!(
            crate::connectors::DownloadConcurrency::from_manifest(value).is_some()
                && seen.contains("separate_playback_stream_v1") && seen.contains("original_cache"),
            "完整下载并发配置需要合法范围和独立原文件能力"
        );
    }
    Ok(())
}
pub fn check_methods(manifest: &Value, report: &Value) -> Result<()> {
    ensure!(report["version"] == 1, "不支持此插件自检版本");
    let methods = report["methods"]
        .as_array()
        .ok_or_else(|| anyhow::anyhow!("缺少已实现方法列表"))?;
    ensure!(methods.len() <= 128, "插件方法过多");
    let mut implemented = std::collections::HashSet::new();
    for name in methods {
        let name = name.as_str().unwrap_or("");
        ensure!(crate::connectors::valid_id(name) && implemented.insert(name), "插件方法无效或重复");
    }
    if manifest["kind"] == "extension" {
        ensure!(implemented.contains("extension_invoke"), "扩展未实现 extension_invoke");
        let registered = report["extensions"].as_array().ok_or_else(|| anyhow::anyhow!("缺少扩展方法列表"))?;
        let declared = manifest["extensions"].as_array().ok_or_else(|| anyhow::anyhow!("缺少扩展声明"))?;
        ensure!(registered.len() == declared.len() &&
            declared.iter().all(|item| registered.contains(&item["method"])), "扩展注册方法与清单不一致");
        return Ok(());
    }
    let bindings: Vec<(&str, &str)> = serde_json::from_str(SOURCE_METHODS)?;
    for (capability, method) in bindings {
        if manifest["capabilities"]
            .as_array()
            .is_some_and(|v| v.iter().any(|v| v == capability))
        {
            ensure!(
                methods.iter().any(|v| v == method),
                "已声明能力 {capability} 未实现方法 {method}"
            );
        }
    }
    Ok(())
}
#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn extension_probe_requires_registered_methods_and_rejects_source_claims() {
        let m = json!({"kind":"extension","extensions":[{"method":"summarize"}],"capabilities":["contract_probe_v1"]});
        validate_manifest(&m).unwrap();
        let report = json!({"version":1,"methods":["extension_invoke"],"extensions":["summarize"]});
        check_methods(&m, &report).unwrap();
        let mut missing = report.clone();
        missing["extensions"] = json!(["other"]);
        assert!(check_methods(&m, &missing).is_err());
        let mut mixed = m;
        mixed["capabilities"] = json!(["search"]);
        assert!(validate_manifest(&mixed).is_err());
    }
    #[test]
    fn capability_contract_is_optional_extensible_and_rejects_false_advertising() {
        let m = json!({"capabilities":["search","resolve","contract_probe_v1","future_v2"],"quality_options":[{"id":"original"}]});
        validate_manifest(&m).unwrap();
        assert!(check_methods(&m, &json!({"version":1,"methods":["search"]})).is_err());
        check_methods(&m, &json!({"version":1,"methods":["search","resolve"]})).unwrap();
        assert!(validate_manifest(&json!({"capabilities":["search","search"]})).is_err());
        assert!(validate_manifest(
            &json!({"capabilities":[],"quality_options":[{"id":"a"},{"id":"a"}]})
        )
        .is_err());
    }
}
