//! User scripts (`.user.js` / `.js`) loaded from `%LOCALAPPDATA%\Waterwolf\userscripts`.
//!
//! Supported metadata keys: `@name`, `@match`, `@include`, `@run-at`
//! (`document-start` or `document-idle`). Matching scripts are injected into
//! pages whose URL matches the patterns; everything runs inside a closure.

use std::path::PathBuf;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UserScript {
    pub name: String,
    pub patterns: Vec<String>,
    pub exclude_patterns: Vec<String>,
    pub run_at_idle: bool,
    pub code: String,
    pub file: String,
}

pub fn dir() -> PathBuf {
    let dir = crate::app::profile_dir().join("userscripts");
    let _ = std::fs::create_dir_all(&dir);
    dir
}

fn parse_meta(code: &str) -> (String, Vec<String>, Vec<String>, bool) {
    let mut name = String::new();
    let mut patterns = Vec::new();
    let mut excludes = Vec::new();
    let mut run_at_idle = false;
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
            "@name" if name.is_empty() => name = value.to_owned(),
            "@match" | "@include" if !value.is_empty() => patterns.push(value.to_owned()),
            "@exclude" | "@exclude-match" if !value.is_empty() => excludes.push(value.to_owned()),
            "@run-at" => run_at_idle = value == "document-idle",
            _ => {},
        }
    }
    if patterns.is_empty() {
        patterns.push("*".to_owned());
    }
    if name.is_empty() {
        name = "User script".to_owned();
    }
    (name, patterns, excludes, run_at_idle)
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

pub fn is_disabled(file: &str) -> bool {
    load_disabled().iter().any(|item| item == file)
}

pub fn set_disabled(file: &str, disabled: bool) {
    let mut list = load_disabled();
    let before = list.len();
    list.retain(|item| item != file);
    if disabled {
        list.push(file.to_owned());
    }
    if list.len() != before || disabled {
        if let Ok(json) = serde_json::to_string(&list) {
            let _ = std::fs::write(disabled_path(), json);
        }
    }
}

pub fn userstyles_dir() -> PathBuf {
    let dir = crate::app::profile_dir().join("userstyles");
    let _ = std::fs::create_dir_all(&dir);
    dir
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
        for line in code.lines().take(40) {
            let line = line.trim();
            if !line.starts_with("/*") && !line.starts_with('*') && !line.starts_with("//") {
                continue;
            }
            let body = line.trim_start_matches("/*").trim_start_matches('*').trim_start_matches("//").trim_end_matches("*/").trim();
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
    let styles = load_userstyles();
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
        if code.trim().is_empty() {
            continue;
        }
        if is_disabled(file_name) {
            continue;
        }
        let (name, patterns, exclude_patterns, run_at_idle) = parse_meta(&code);
        scripts.push(UserScript {
            name,
            patterns,
            exclude_patterns,
            run_at_idle,
            code,
            file: file_name.to_owned(),
        });
    }
    scripts.sort_by(|a, b| a.file.cmp(&b.file));
    scripts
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
        let run = format!(
            "(function(){{var pats=[{patterns}];var ex=[{excludes}];var ok=false;for(var i=0;i<pats.length;i++){{try{{if(pats[i].test(location.href)){{ok=true;break;}}}}catch(e){{}}}}if(!ok)return;for(var j=0;j<ex.length;j++){{try{{if(ex[j].test(location.href))return;}}catch(e){{}}}}try{{\n{code}\n}}catch(e){{try{{console.error('waterwolf userscript '+{name}+': '+(e&&e.message?e.message:e));}}catch(_){{}}}}}})();"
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
        let code = "// ==UserScript==\n// @name Test\n// @match *://*.example.com/*\n// @run-at document-idle\n// ==/UserScript==\nconsole.log('hi');";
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
}
