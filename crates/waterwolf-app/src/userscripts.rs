//! User scripts (`.user.js` / `.js`) and user styles (`.css`) stored in the
//! profile folders `userscripts` and `userstyles`.
//!
//! Supported metadata: `@name`, `@namespace`, `@description`, `@version`,
//! `@match`/`@include`, `@exclude`/`@exclude-match`, `@run-at`, `@grant`,
//! `@require`, `@updateURL`, `@downloadURL`. Scripts get the common GM_* API
//! (`GM_getValue`, `GM_setValue`, `GM_deleteValue`, `GM_listValues`,
//! `GM_xmlhttpRequest`, `GM_addStyle`, `GM_openInTab`) and `unsafeWindow`.

use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};

#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct ScriptMeta {
    pub name: String,
    pub namespace: String,
    pub description: String,
    pub version: String,
    pub patterns: Vec<String>,
    pub exclude_patterns: Vec<String>,
    pub run_at_idle: bool,
    pub grants: Vec<String>,
    pub requires: Vec<String>,
    pub update_url: String,
    pub download_url: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UserScript {
    pub name: String,
    pub version: String,
    pub description: String,
    pub patterns: Vec<String>,
    pub exclude_patterns: Vec<String>,
    pub run_at_idle: bool,
    pub code: String,
    pub file: String,
    pub grants: Vec<String>,
    pub requires: Vec<String>,
    pub requires_code: Vec<String>,
    pub update_url: String,
    pub download_url: String,
}

pub fn dir() -> PathBuf {
    let dir = crate::app::profile_dir().join("userscripts");
    let _ = std::fs::create_dir_all(&dir);
    dir
}

pub fn requires_dir() -> PathBuf {
    let dir = dir().join("requires");
    let _ = std::fs::create_dir_all(&dir);
    dir
}

pub fn parse_meta_full(code: &str) -> ScriptMeta {
    let mut meta = ScriptMeta::default();
    let mut in_block = false;
    for line in code.lines() {
        let line = line.trim();
        if line.starts_with("// ==UserScript==") {
            in_block = true;
            continue;
        }
        if line.starts_with("// ==/UserScript==") {
            break;
        }
        if !in_block {
            continue;
        }
        let body = line.strip_prefix("//").unwrap_or(line).trim();
        let Some((key, value)) = body.split_once(char::is_whitespace) else {
            continue;
        };
        let value = value.trim();
        match key.trim() {
            "@name" if meta.name.is_empty() => meta.name = value.to_owned(),
            "@namespace" if meta.namespace.is_empty() => meta.namespace = value.to_owned(),
            "@description" if meta.description.is_empty() => meta.description = value.to_owned(),
            "@version" if meta.version.is_empty() => meta.version = value.to_owned(),
            "@match" | "@include" if !value.is_empty() => meta.patterns.push(value.to_owned()),
            "@exclude" | "@exclude-match" if !value.is_empty() => meta.exclude_patterns.push(value.to_owned()),
            "@run-at" => meta.run_at_idle = value == "document-idle" || value == "document-end",
            "@grant" if !value.is_empty() => meta.grants.push(value.to_owned()),
            "@require" if !value.is_empty() => meta.requires.push(value.to_owned()),
            "@updateURL" | "@updateUrl" if !value.is_empty() => meta.update_url = value.to_owned(),
            "@downloadURL" | "@downloadUrl" if !value.is_empty() => meta.download_url = value.to_owned(),
            _ => {},
        }
    }
    if meta.patterns.is_empty() {
        meta.patterns.push("*".to_owned());
    }
    if meta.name.is_empty() {
        meta.name = "User script".to_owned();
    }
    meta
}

fn parse_meta(code: &str) -> (String, Vec<String>, Vec<String>, bool) {
    let meta = parse_meta_full(code);
    (meta.name, meta.patterns, meta.exclude_patterns, meta.run_at_idle)
}

pub fn disabled_path() -> PathBuf {
    dir().join("disabled.json")
}

fn load_disabled() -> Vec<String> {
    std::fs::read_to_string(disabled_path())
        .ok()
        .and_then(|raw| serde_json::from_str(&raw).ok())
        .unwrap_or_default()
}

fn save_disabled(list: &[String]) {
    if let Ok(json) = serde_json::to_string(list) {
        let _ = std::fs::write(disabled_path(), json);
    }
}

pub fn is_disabled(file: &str) -> bool {
    load_disabled().iter().any(|item| item == file)
}

pub fn set_disabled(file: &str, disabled: bool) {
    let mut list = load_disabled();
    list.retain(|item| item != file);
    if disabled {
        list.push(file.to_owned());
    }
    save_disabled(&list);
}

pub fn userstyles_dir() -> PathBuf {
    let dir = crate::app::profile_dir().join("userstyles");
    let _ = std::fs::create_dir_all(&dir);
    dir
}

fn styles_disabled_path() -> PathBuf {
    userstyles_dir().join("disabled.json")
}

fn load_styles_disabled() -> Vec<String> {
    std::fs::read_to_string(styles_disabled_path())
        .ok()
        .and_then(|raw| serde_json::from_str(&raw).ok())
        .unwrap_or_default()
}

pub fn is_style_disabled(file: &str) -> bool {
    load_styles_disabled().iter().any(|item| item == file)
}

pub fn set_style_disabled(file: &str, disabled: bool) {
    let mut list = load_styles_disabled();
    list.retain(|item| item != file);
    if disabled {
        list.push(file.to_owned());
    }
    if let Ok(json) = serde_json::to_string(&list) {
        let _ = std::fs::write(styles_disabled_path(), json);
    }
}

/// Load user CSS files from the profile `userstyles` folder. Optional
/// `@match` lines in the leading comment restrict the CSS to matching URLs.
pub fn load_userstyles() -> Vec<(String, Vec<String>, String)> {
    let mut out = Vec::new();
    let Ok(entries) = std::fs::read_dir(userstyles_dir()) else {
        return out;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.extension().and_then(|ext| ext.to_str()) != Some("css") {
            continue;
        }
        let Ok(code) = std::fs::read_to_string(&path) else {
            continue;
        };
        let file = path.file_name().and_then(|name| name.to_str()).unwrap_or("style.css").to_owned();
        let mut patterns = Vec::new();
        for line in code.lines().take(60) {
            let line = line.trim();
            if !line.starts_with("/*") && !line.starts_with('*') && !line.starts_with("//") {
                continue;
            }
            let body = line
                .trim_start_matches("/*")
                .trim_start_matches('*')
                .trim_start_matches("//")
                .trim_end_matches("*/")
                .trim();
            if let Some(value) = body.strip_prefix("@match").or_else(|| body.strip_prefix("@include")) {
                let value = value.trim();
                if !value.is_empty() {
                    patterns.push(value.to_owned());
                }
            }
        }
        if patterns.is_empty() {
            patterns.push("*".to_owned());
        }
        out.push((file, patterns, code));
    }
    out.sort_by(|a, b| a.0.cmp(&b.0));
    out
}

pub fn userstyles_script() -> Option<String> {
    let styles: Vec<_> = load_userstyles()
        .into_iter()
        .filter(|(file, _, _)| !is_style_disabled(file))
        .collect();
    if styles.is_empty() {
        return None;
    }
    let entries: Vec<serde_json::Value> = styles
        .iter()
        .map(|(name, patterns, css)| {
            serde_json::json!({
                "name": name,
                "pats": patterns.iter().map(|p| format!("^{}$", pattern_regex(p).trim_start_matches('^').trim_end_matches('$'))).collect::<Vec<_>>(),
                "css": css,
            })
        })
        .collect();
    let data = serde_json::to_string(&entries).ok()?;
    Some(format!(
        r#"(function(){{
  var styles={data};
  function apply(){{
    var old=document.querySelectorAll('style[data-waterwolf-userstyle]');
    for(var i=0;i<old.length;i++)old[i].remove();
    var root=document.head||document.documentElement;
    if(!root)return;
    for(var j=0;j<styles.length;j++){{
      var ok=false;
      for(var k=0;k<styles[j].pats.length;k++){{
        try{{ if(new RegExp(styles[j].pats[k]).test(location.href)){{ok=true;break;}} }}catch(e){{}}
      }}
      if(!ok)continue;
      var el=document.createElement('style');
      el.setAttribute('data-waterwolf-userstyle',styles[j].name);
      el.textContent=styles[j].css;
      root.appendChild(el);
    }}
  }}
  if(document.readyState==='loading')document.addEventListener('DOMContentLoaded',apply);else apply();
}})();"#
    ))
}

fn require_cache_path(url: &str) -> PathBuf {
    let digest = Sha256::digest(url.as_bytes());
    let name: String = digest.iter().map(|byte| format!("{byte:02x}")).collect();
    requires_dir().join(format!("{name}.js"))
}

fn load_requires(urls: &[String]) -> Vec<String> {
    urls.iter()
        .filter_map(|url| std::fs::read_to_string(require_cache_path(url)).ok())
        .collect()
}

pub fn load_scripts() -> Vec<UserScript> {
    let mut scripts = Vec::new();
    let Ok(entries) = std::fs::read_dir(dir()) else {
        return scripts;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        let file_name = path.file_name().and_then(|name| name.to_str()).unwrap_or("");
        let is_js = file_name.ends_with(".user.js") || file_name.ends_with(".js");
        if !is_js {
            continue;
        }
        let Ok(code) = std::fs::read_to_string(&path) else {
            continue;
        };
        if code.trim().is_empty() || is_disabled(file_name) {
            continue;
        }
        let meta = parse_meta_full(&code);
        scripts.push(UserScript {
            name: meta.name,
            version: meta.version,
            description: meta.description,
            patterns: meta.patterns,
            exclude_patterns: meta.exclude_patterns,
            run_at_idle: meta.run_at_idle,
            code,
            file: file_name.to_owned(),
            grants: meta.grants,
            requires_code: load_requires(&meta.requires),
            requires: meta.requires,
            update_url: meta.update_url,
            download_url: meta.download_url,
        });
    }
    scripts.sort_by(|a, b| a.file.cmp(&b.file));
    scripts
}

/// Download missing `@require` files into the cache. Runs on a background
/// thread from the engine.
pub fn sync_requires() -> usize {
    let mut fetched = 0;
    for script in load_scripts() {
        for url in &script.requires {
            let path = require_cache_path(url);
            if path.is_file() {
                continue;
            }
            if let Ok(bytes) = crate::net::http_get(url, None, 8 * 1024 * 1024) {
                if std::fs::write(&path, bytes).is_ok() {
                    fetched += 1;
                }
            }
        }
    }
    fetched
}

fn sanitize_filename(name: &str, extension: &str) -> String {
    let cleaned: String = name
        .trim()
        .chars()
        .map(|ch| {
            if ch.is_alphanumeric() || matches!(ch, '-' | '_' | '.') {
                ch
            } else {
                '-'
            }
        })
        .collect();
    let cleaned = cleaned.trim_matches('-').trim_matches('.').to_owned();
    let base = if cleaned.is_empty() { "item".to_owned() } else { cleaned.chars().take(60).collect() };
    format!("{base}{extension}")
}

fn unique_path(dir: &Path, filename: &str) -> PathBuf {
    let candidate = dir.join(filename);
    if !candidate.exists() {
        return candidate;
    }
    let path = Path::new(filename);
    let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or("item");
    let ext = path.extension().and_then(|s| s.to_str()).unwrap_or("js");
    for index in 2..1000 {
        let candidate = dir.join(format!("{stem}-{index}.{ext}"));
        if !candidate.exists() {
            return candidate;
        }
    }
    dir.join(format!("{stem}-{}.{ext}", crate::timeutil::now_unix()))
}

/// Create or overwrite a userscript. Returns the stored file name.
pub fn save_script(file: Option<&str>, name: &str, code: &str) -> Result<String, String> {
    let code = code.trim();
    if code.is_empty() {
        return Err("скрипт пуст".to_owned());
    }
    let target = if let Some(file) = file.filter(|file| !file.trim().is_empty()) {
        if file.contains('/') || file.contains('\\') || file.contains("..") {
            return Err("некорректное имя файла".to_owned());
        }
        dir().join(file)
    } else {
        let filename = if name.ends_with(".user.js") || name.ends_with(".js") {
            name.to_owned()
        } else {
            sanitize_filename(name, ".user.js")
        };
        unique_path(&dir(), &filename)
    };
    let file = target
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("script.user.js")
        .to_owned();
    std::fs::write(&target, code).map_err(|err| format!("не удалось сохранить скрипт: {err}"))?;
    set_disabled(&file, false);
    Ok(file)
}

pub fn delete_script(file: &str) -> Result<(), String> {
    if file.contains('/') || file.contains('\\') || file.contains("..") {
        return Err("некорректное имя файла".to_owned());
    }
    let path = dir().join(file);
    if path.is_file() {
        std::fs::remove_file(&path).map_err(|err| format!("не удалось удалить скрипт: {err}"))?;
    }
    set_disabled(file, false);
    Ok(())
}

/// Create or overwrite a user style. Returns the stored file name.
pub fn save_style(file: Option<&str>, name: &str, code: &str) -> Result<String, String> {
    let code = code.trim();
    if code.is_empty() {
        return Err("стиль пуст".to_owned());
    }
    let target = if let Some(file) = file.filter(|file| !file.trim().is_empty()) {
        if file.contains('/') || file.contains('\\') || file.contains("..") {
            return Err("некорректное имя файла".to_owned());
        }
        userstyles_dir().join(file)
    } else {
        let filename = if name.ends_with(".css") { name.to_owned() } else { sanitize_filename(name, ".css") };
        unique_path(&userstyles_dir(), &filename)
    };
    let file = target
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("style.css")
        .to_owned();
    std::fs::write(&target, code).map_err(|err| format!("не удалось сохранить стиль: {err}"))?;
    set_style_disabled(&file, false);
    Ok(file)
}

pub fn delete_style(file: &str) -> Result<(), String> {
    if file.contains('/') || file.contains('\\') || file.contains("..") {
        return Err("некорректное имя файла".to_owned());
    }
    let path = userstyles_dir().join(file);
    if path.is_file() {
        std::fs::remove_file(&path).map_err(|err| format!("не удалось удалить стиль: {err}"))?;
    }
    set_style_disabled(file, false);
    Ok(())
}

/// Check `@updateURL`/`@downloadURL` for newer script and style versions.
pub fn check_updates() -> Result<Vec<String>, String> {
    let mut updated = Vec::new();
    let mut errors = Vec::new();
    for entry in std::fs::read_dir(dir()).into_iter().flatten().flatten() {
        let path = entry.path();
        let Some(file) = path.file_name().and_then(|name| name.to_str()).map(str::to_owned) else {
            continue;
        };
        if !(file.ends_with(".user.js") || file.ends_with(".js")) {
            continue;
        }
        let Ok(code) = std::fs::read_to_string(&path) else { continue; };
        let meta = parse_meta_full(&code);
        let url = if !meta.update_url.is_empty() {
            meta.update_url.clone()
        } else if !meta.download_url.is_empty() {
            meta.download_url.clone()
        } else {
            continue;
        };
        match crate::net::http_get(&url, None, 4 * 1024 * 1024) {
            Ok(bytes) => {
                let remote = String::from_utf8_lossy(&bytes).into_owned();
                let remote_meta = parse_meta_full(&remote);
                if remote_meta.version.is_empty()
                    || meta.version.is_empty()
                    || !crate::updater::is_newer(&remote_meta.version, &meta.version)
                {
                    continue;
                }
                if std::fs::write(&path, remote).is_ok() {
                    updated.push(meta.name);
                }
            },
            Err(err) => errors.push(format!("{file}: {err}")),
        }
    }
    for entry in std::fs::read_dir(userstyles_dir()).into_iter().flatten().flatten() {
        let path = entry.path();
        let Some(file) = path.file_name().and_then(|name| name.to_str()).map(str::to_owned) else {
            continue;
        };
        if !file.ends_with(".css") {
            continue;
        }
        let Ok(code) = std::fs::read_to_string(&path) else { continue; };
        let Some((version, url)) = style_meta(&code) else { continue; };
        match crate::net::http_get(&url, None, 4 * 1024 * 1024) {
            Ok(bytes) => {
                let remote = String::from_utf8_lossy(&bytes).into_owned();
                if let Some((remote_version, _)) = style_meta(&remote) {
                    if crate::updater::is_newer(&remote_version, &version) && std::fs::write(&path, remote).is_ok() {
                        updated.push(file);
                    }
                }
            },
            Err(err) => errors.push(format!("{file}: {err}")),
        }
    }
    if updated.is_empty() && !errors.is_empty() {
        Err(errors.join("; "))
    } else {
        Ok(updated)
    }
}

fn style_meta(code: &str) -> Option<(String, String)> {
    let mut version = String::new();
    let mut url = String::new();
    for line in code.lines().take(80) {
        let line = line.trim();
        if !line.starts_with("/*") && !line.starts_with('*') && !line.starts_with("//") {
            continue;
        }
        let body = line
            .trim_start_matches("/*")
            .trim_start_matches('*')
            .trim_start_matches("//")
            .trim_end_matches("*/")
            .trim();
        if let Some(value) = body.strip_prefix("@version") {
            version = value.trim().to_owned();
        }
        if let Some(value) = body.strip_prefix("@updateURL").or_else(|| body.strip_prefix("@updateUrl")) {
            url = value.trim().to_owned();
        }
    }
    if version.is_empty() || url.is_empty() {
        None
    } else {
        Some((version, url))
    }
}

fn escape_regex_char(ch: char) -> String {
    match ch {
        '.' | '+' | '?' | '^' | '$' | '{' | '}' | '(' | ')' | '|' | '[' | ']' | '\\' => {
            format!("\\{ch}")
        },
        other => other.to_string(),
    }
}

/// Convert a `@match`/`@include` pattern to a JavaScript regex source.
pub fn pattern_regex(pattern: &str) -> String {
    let pattern = pattern.trim();
    if pattern.is_empty() || pattern == "*" {
        return "^.*$".to_owned();
    }
    let (scheme, rest) = match pattern.split_once("://") {
        Some((scheme, rest)) => (scheme, rest),
        None => ("*", pattern),
    };
    let scheme_re = match scheme {
        "*" => "https?".to_owned(),
        other => other.chars().map(escape_regex_char).collect::<String>(),
    };
    let (host, path) = match rest.find('/') {
        Some(index) => (&rest[..index], &rest[index..]),
        None => (rest, "/*"),
    };
    let host_re = if host == "*" {
        "[^/]+".to_owned()
    } else if let Some(domain) = host.strip_prefix("*.") {
        let domain: String = domain.chars().map(escape_regex_char).collect();
        format!("([^/]+\\.)?{domain}")
    } else if let Some(domain) = host.strip_prefix('*') {
        let domain: String = domain.chars().map(escape_regex_char).collect();
        format!("[^/]*{domain}")
    } else {
        host.chars().map(escape_regex_char).collect::<String>()
    };
    let mut path_re = String::new();
    for ch in path.chars() {
        if ch == '*' {
            path_re.push_str(".*");
        } else {
            path_re.push_str(&escape_regex_char(ch));
        }
    }
    format!("^{scheme_re}://{host_re}(:[0-9]+)?{path_re}$")
}

fn gm_shim(namespace: &str) -> String {
    let ns = serde_json::to_string(namespace).unwrap_or_else(|_| "\"script\"".to_owned());
    format!(
        r#"(function(){{
  var NS={ns};
  function storeKey(k){{return '__ww_gm_'+NS+':'+k;}}
  var GM_getValue=function(k,d){{try{{var v=localStorage.getItem(storeKey(k));return v===null?(d===undefined?undefined:JSON.parse(v===null?null:v)):JSON.parse(v);}}catch(e){{return d;}}}};
  window.GM_getValue=function(k,d){{try{{var raw=localStorage.getItem(storeKey(k));if(raw===null)return d;try{{return JSON.parse(raw);}}catch(e){{return raw;}}}}catch(e){{return d;}}}};
  window.GM_setValue=function(k,v){{try{{localStorage.setItem(storeKey(k),JSON.stringify(v));}}catch(e){{}}}};
  window.GM_deleteValue=function(k){{try{{localStorage.removeItem(storeKey(k));}}catch(e){{}}}};
  window.GM_listValues=function(){{var out=[];try{{for(var i=0;i<localStorage.length;i++){{var key=localStorage.key(i);if(key&&key.indexOf('__ww_gm_'+NS+':')===0)out.push(key.slice(('__ww_gm_'+NS+':').length));}}}}catch(e){{}}return out;}};
  window.GM_addStyle=function(css){{var el=document.createElement('style');el.textContent=css;(document.head||document.documentElement).appendChild(el);return el;}};
  window.GM_openInTab=function(url){{window.open(url,'_blank');}};
  window.GM_xmlhttpRequest=function(details){{details=details||{{}};var ctrl=(typeof AbortController!=='undefined')?new AbortController():null;var done=false;var finish=function(fn,arg){{if(done)return;done=true;try{{if(typeof fn==='function')fn(arg);}}catch(e){{}}}};fetch(details.url,{{method:details.method||'GET',headers:details.headers||{{}},body:details.data||undefined,signal:ctrl?ctrl.signal:undefined}}).then(function(resp){{return resp.text().then(function(text){{return {{status:resp.status,statusText:resp.statusText,responseText:text,responseHeaders:''}};}});}}).then(function(resp){{resp.finalUrl=details.url;finish(details.onload,resp);}}).catch(function(err){{finish(details.onerror,{{error:err&&err.message?err.message:String(err)}});}});return {{abort:function(){{if(ctrl)ctrl.abort();}}}};}};
  window.unsafeWindow=window;
  window.GM=window.GM||{{}};
  window.GM.getValue=window.GM_getValue;window.GM.setValue=window.GM_setValue;window.GM.deleteValue=window.GM_deleteValue;window.GM.listValues=window.GM_listValues;window.GM.xmlHttpRequest=window.GM_xmlhttpRequest;window.GM.addStyle=window.GM_addStyle;window.GM.openInTab=window.GM_openInTab;
}})();"#
    )
}

pub fn injection_script(scripts: &[UserScript]) -> String {
    let mut out = String::new();
    for script in scripts {
        let patterns = script
            .patterns
            .iter()
            .map(|pattern| format!("/{}/", pattern_regex(pattern).replace('/', "\\/")))
            .collect::<Vec<_>>()
            .join(",");
        let name = serde_json::to_string(&script.name).unwrap_or_else(|_| "\"script\"".to_owned());
        let code = script.code.replace("</script", "<\\/script");
        let excludes = script
            .exclude_patterns
            .iter()
            .map(|pattern| format!("/{}/", pattern_regex(pattern).replace('/', "\\/")))
            .collect::<Vec<_>>()
            .join(",");
        let namespace = format!("{}/{}", script.file, script.name);
        let shim = if script.grants.iter().any(|grant| grant == "none") {
            String::new()
        } else {
            gm_shim(&namespace)
        };
        let requires = script
            .requires_code
            .iter()
            .map(|code| code.replace("</script", "<\\/script"))
            .collect::<Vec<_>>()
            .join("\n");
        let body = format!("{requires}\n{code}");
        let run = format!(
            "(function(){{var pats=[{patterns}];var ex=[{excludes}];var ok=false;for(var i=0;i<pats.length;i++){{try{{if(pats[i].test(location.href)){{ok=true;break;}}}}catch(e){{}}}}if(!ok)return;for(var j=0;j<ex.length;j++){{try{{if(ex[j].test(location.href))return;}}catch(e){{}}}}try{{\n{shim}\n(function(){{{body}\n}})();\n}}catch(e){{try{{console.error('waterwolf userscript '+{name}+': '+(e&&e.message?e.message:e));}}catch(_){{}}}}}})();"
        );
        if script.run_at_idle {
            out.push_str(&format!(
                "try{{(function(){{var run=function(){{{run}}};if(document.readyState==='loading')document.addEventListener('DOMContentLoaded',run);else run();}})();}}catch(e){{}}\n"
            ));
        } else {
            out.push_str(&format!("try{{{run}}}catch(e){{}}\n"));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_metadata() {
        let code = "// ==UserScript==\n// @name Test\n// @namespace ns\n// @version 1.2\n// @match *://*.example.com/*\n// @run-at document-idle\n// @grant GM_setValue\n// @require https://example/req.js\n// @updateURL https://example/upd.user.js\n// ==/UserScript==\nconsole.log('hi');";
        let meta = parse_meta_full(code);
        assert_eq!(meta.name, "Test");
        assert_eq!(meta.version, "1.2");
        assert_eq!(meta.patterns, vec!["*://*.example.com/*".to_owned()]);
        assert!(meta.exclude_patterns.is_empty());
        assert!(meta.run_at_idle);
        assert_eq!(meta.grants, vec!["GM_setValue".to_owned()]);
        assert_eq!(meta.requires, vec!["https://example/req.js".to_owned()]);
        assert_eq!(meta.update_url, "https://example/upd.user.js");
        let (name, patterns, excludes, idle) = parse_meta(code);
        assert_eq!(name, "Test");
        assert_eq!(patterns, vec!["*://*.example.com/*".to_owned()]);
        assert!(excludes.is_empty());
        assert!(idle);
    }

    #[test]
    fn match_patterns() {
        assert_eq!(pattern_regex("*://*.example.com/*"), "^https?://([^/]+\\.)?example\\.com(:[0-9]+)?/.*$");
        assert_eq!(pattern_regex("https://example.com/*"), "^https://example\\.com(:[0-9]+)?/.*$");
        assert_eq!(pattern_regex("*"), "^.*$");
    }

    #[test]
    fn injection_contains_gm_api() {
        let script = UserScript {
            name: "Test".to_owned(),
            version: "1".to_owned(),
            description: String::new(),
            patterns: vec!["*".to_owned()],
            exclude_patterns: Vec::new(),
            run_at_idle: false,
            code: "GM_setValue('a', 1);".to_owned(),
            file: "test.user.js".to_owned(),
            grants: vec!["GM_setValue".to_owned()],
            requires: Vec::new(),
            requires_code: Vec::new(),
            update_url: String::new(),
            download_url: String::new(),
        };
        let script_text = injection_script(&[script]);
        assert!(script_text.contains("GM_setValue"));
        assert!(script_text.contains("GM_xmlhttpRequest"));
    }
}
