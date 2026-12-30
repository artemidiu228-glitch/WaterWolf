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
    pub run_at_idle: bool,
    pub code: String,
    pub file: String,
}

pub fn dir() -> PathBuf {
    let dir = crate::app::profile_dir().join("userscripts");
    let _ = std::fs::create_dir_all(&dir);
    dir
}

fn parse_meta(code: &str) -> (String, Vec<String>, bool) {
    let mut name = String::new();
    let mut patterns = Vec::new();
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
    (name, patterns, run_at_idle)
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
        let (name, patterns, run_at_idle) = parse_meta(&code);
        scripts.push(UserScript {
            name,
            patterns,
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
        let run = format!(
            "(function(){{var pats=[{patterns}];var ok=false;for(var i=0;i<pats.length;i++){{try{{if(pats[i].test(location.href)){{ok=true;break;}}}}catch(e){{}}}}if(!ok)return;try{{\n{code}\n}}catch(e){{try{{console.error('waterwolf userscript '+{name}+': '+(e&&e.message?e.message:e));}}catch(_){{}}}}}})();"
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
        let (name, patterns, idle) = parse_meta(code);
        assert_eq!(name, "Test");
        assert_eq!(patterns, vec!["*://*.example.com/*".to_owned()]);
        assert!(idle);
    }

    #[test]
    fn match_patterns() {
        assert_eq!(pattern_regex("*://*.example.com/*"), "^https?://([^/]+\\.)?example\\.com(:[0-9]+)?/.*$");
        assert_eq!(pattern_regex("https://example.com/*"), "^https://example\\.com(:[0-9]+)?/.*$");
        assert_eq!(pattern_regex("*"), "^.*$");
    }
}
