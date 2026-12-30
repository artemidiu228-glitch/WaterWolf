//! In-place page translation using the public Google Translate web endpoint.
//! The host fetches translations for the page's text nodes and injects a
//! script that replaces the nodes while keeping the original DOM structure;
//! running the action again restores the original text.

const ENDPOINT: &str = "https://clients5.google.com/translate_a/t";
const FALLBACK_ENDPOINT: &str = "https://translate.googleapis.com/translate_a/single";

pub fn supported_language(code: &str) -> bool {
    matches!(
        code,
        "ru" | "en" | "de" | "fr" | "es" | "it" | "pt" | "zh" | "ja" | "tr" | "uk"
    )
}

pub fn language_name(code: &str) -> &'static str {
    match code {
        "ru" => "русский",
        "en" => "английский",
        "de" => "немецкий",
        "fr" => "французский",
        "es" => "испанский",
        "it" => "итальянский",
        "pt" => "португальский",
        "zh" => "китайский",
        "ja" => "японский",
        "tr" => "турецкий",
        "uk" => "украинский",
        _ => "русский",
    }
}

fn translate_chunk(text: &str, target: &str) -> Result<String, String> {
    let encoded: String = url::form_urlencoded::byte_serialize(text.as_bytes()).collect();
    let primary = format!(
        "{ENDPOINT}?client=dict-chrome-ex&sl=auto&tl={target}&q={encoded}"
    );
    let primary_error = match crate::net::http_get(&primary, Some("application/json"), 2 * 1024 * 1024)
        .and_then(|bytes| parse_response(&bytes))
    {
        Ok(translated) => return Ok(translated),
        Err(err) => err,
    };
    let fallback = format!("{FALLBACK_ENDPOINT}?client=gtx&sl=auto&tl={target}&dt=t&q={encoded}");
    crate::net::http_get(&fallback, Some("application/json"), 2 * 1024 * 1024)
        .and_then(|bytes| parse_response(&bytes))
        .map_err(|err| {
            if primary_error.is_empty() {
                err
            } else {
                format!("{primary_error}; резервный endpoint: {err}")
            }
        })
}

pub fn parse_response(bytes: &[u8]) -> Result<String, String> {
    let value: serde_json::Value =
        serde_json::from_slice(bytes).map_err(|err| format!("ответ переводчика: {err}"))?;
    let Some(first) = value.get(0).and_then(|v| v.as_array()) else {
        return Err("переводчик вернул пустой ответ".to_owned());
    };
    if let Some(translated) = first.first().and_then(|v| v.as_str()) {
        return Ok(translated.to_owned());
    }
    let mut out = String::new();
    for segment in first {
        if let Some(text) = segment.get(0).and_then(|v| v.as_str()) {
            out.push_str(text);
        }
    }
    if out.is_empty() {
        Err("переводчик вернул пустой ответ".to_owned())
    } else {
        Ok(out)
    }
}

fn split_text(text: &str, limit: usize) -> Vec<String> {
    if text.chars().count() <= limit {
        return vec![text.to_owned()];
    }
    let mut chunks = Vec::new();
    let mut current = String::new();
    let mut current_len = 0usize;
    for sentence in text.split_inclusive(|ch: char| matches!(ch, '.' | '!' | '?' | '\n' | '。' | '！' | '？')) {
        let len = sentence.chars().count();
        if current_len > 0 && current_len + len > limit {
            chunks.push(std::mem::take(&mut current));
            current_len = 0;
        }
        if len > limit {
            let mut piece = String::new();
            let mut piece_len = 0usize;
            for ch in sentence.chars() {
                if piece_len >= limit {
                    chunks.push(std::mem::take(&mut piece));
                    piece_len = 0;
                }
                piece.push(ch);
                piece_len += 1;
            }
            if !piece.is_empty() {
                chunks.push(piece);
            }
        } else {
            current.push_str(sentence);
            current_len += len;
        }
    }
    if !current.is_empty() {
        chunks.push(current);
    }
    chunks
}

fn wrap_whitespace(original: &str, translated: &str) -> String {
    let leading: String = original.chars().take_while(|ch| ch.is_whitespace()).collect();
    let trailing: String = original
        .chars()
        .rev()
        .take_while(|ch| ch.is_whitespace())
        .collect::<String>()
        .chars()
        .rev()
        .collect();
    format!("{leading}{}{trailing}", translated.trim())
}

/// Translate a single block of text, splitting long paragraphs into chunks.
pub fn translate_text(text: &str, target: &str) -> Result<String, String> {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return Ok(text.to_owned());
    }
    let target = if supported_language(target) { target } else { "ru" };
    let chunks = split_text(trimmed, 1400);
    let mut out = String::new();
    for chunk in chunks {
        let translated = translate_chunk(&chunk, target)?;
        out.push_str(&translated);
    }
    Ok(wrap_whitespace(text, &out))
}

fn parse_batch_response(bytes: &[u8], expected: usize) -> Result<Vec<String>, String> {
    let value: serde_json::Value =
        serde_json::from_slice(bytes).map_err(|err| format!("ответ переводчика: {err}"))?;
    let Some(list) = value.as_array() else {
        return Err("переводчик вернул пустой ответ".to_owned());
    };
    let mut out = Vec::with_capacity(expected);
    for item in list {
        if let Some(text) = item.get(0).and_then(|v| v.as_str()) {
            out.push(text.to_owned());
        } else if let Some(text) = item.as_str() {
            out.push(text.to_owned());
        } else if let Some(parts) = item.as_array() {
            let mut joined = String::new();
            for part in parts {
                if let Some(text) = part.as_str() {
                    joined.push_str(text);
                } else if let Some(text) = part.get(0).and_then(|v| v.as_str()) {
                    joined.push_str(text);
                }
            }
            out.push(joined);
        } else {
            out.push(String::new());
        }
    }
    if out.len() != expected {
        return Err(format!(
            "переводчик вернул {} фрагментов вместо {expected}",
            out.len()
        ));
    }
    Ok(out)
}

fn translate_batch_primary(texts: &[String], target: &str) -> Result<Vec<String>, String> {
    let mut url = format!("{ENDPOINT}?client=dict-chrome-ex&sl=auto&tl={target}");
    for text in texts {
        let encoded: String = url::form_urlencoded::byte_serialize(text.as_bytes()).collect();
        url.push_str("&q=");
        url.push_str(&encoded);
    }
    let bytes = crate::net::http_get(&url, Some("application/json"), 4 * 1024 * 1024)?;
    parse_batch_response(&bytes, texts.len())
}

/// Translate a list of text nodes (runs on a background thread), batching
/// many nodes into one HTTP request to keep page translation fast.
pub fn translate_all(texts: &[String], target: &str) -> Result<Vec<String>, String> {
    let target = if supported_language(target) { target } else { "ru" };
    let mut out = Vec::with_capacity(texts.len());
    let mut index = 0usize;
    while index < texts.len() {
        if texts[index].trim().is_empty() {
            out.push(texts[index].clone());
            index += 1;
            continue;
        }
        let mut batch: Vec<String> = Vec::new();
        let mut chars = 0usize;
        while index < texts.len() && batch.len() < 40 {
            let trimmed = texts[index].trim();
            if trimmed.is_empty() {
                break;
            }
            let len = trimmed.chars().count();
            if !batch.is_empty() && chars + len > 1400 {
                break;
            }
            if len > 1400 {
                break;
            }
            batch.push(trimmed.to_owned());
            chars += len;
            index += 1;
        }
        if batch.is_empty() {
            let text = &texts[index];
            out.push(translate_text(text, &target)?);
            index += 1;
            continue;
        }
        let translated = match translate_batch_primary(&batch, &target) {
            Ok(list) => list,
            Err(_) => {
                let mut fallback = Vec::with_capacity(batch.len());
                for item in &batch {
                    fallback.push(translate_chunk(item, &target)?);
                }
                fallback
            },
        };
        for (original, translated) in batch.iter().zip(translated.iter()) {
            out.push(wrap_whitespace(original, translated));
        }
    }
    Ok(out)
}

/// JavaScript that collects visible text nodes as a JSON string.
pub fn collect_script() -> &'static str {
    r#"(function(){
  var out=[];
  var seen={};
  var walker=document.createTreeWalker(document.body||document.documentElement,NodeFilter.SHOW_TEXT,null);
  var node;
  function skip(parent){
    if(!parent)return true;
    var tag=parent.nodeName?parent.nodeName.toUpperCase():'';
    if(tag==='SCRIPT'||tag==='STYLE'||tag==='NOSCRIPT'||tag==='TEXTAREA'||tag==='CODE'||tag==='PRE')return true;
    if(parent.isContentEditable)return true;
    return false;
  }
  while((node=walker.nextNode())){
    var text=node.nodeValue||'';
    var trimmed=text.trim();
    if(trimmed.length<2||trimmed.length>3000)continue;
    if(!/[A-Za-z\u0400-\u04FF]/.test(trimmed))continue;
    if(skip(node.parentElement))continue;
    if(seen[trimmed])continue;
    seen[trimmed]=true;
    out.push(trimmed);
    if(out.length>=220)break;
  }
  return JSON.stringify(out);
})()"#
}

/// JavaScript that applies translations to text nodes and remembers originals.
pub fn apply_script(originals: &[String], translated: &[String], target: &str) -> String {
    let map: std::collections::HashMap<&str, &str> = originals
        .iter()
        .zip(translated.iter())
        .map(|(a, b)| (a.as_str(), b.as_str()))
        .collect();
    let data = serde_json::to_string(&map).unwrap_or_else(|_| "{}".to_owned());
    let target = serde_json::to_string(target).unwrap_or_else(|_| "\"ru\"".to_owned());
    format!(
        r#"(function(){{
  if(window.__wwTranslateRestore&&window.__wwTranslateRestore.length){{
    for(var i=0;i<window.__wwTranslateRestore.length;i++){{
      try{{window.__wwTranslateRestore[i][0].nodeValue=window.__wwTranslateRestore[i][1];}}catch(e){{}}
    }}
    window.__wwTranslateRestore=[];
    window.__wwTranslatedLang='';
    return 'restored';
  }}
  var map={data};
  var changed=0;
  var restore=[];
  var walker=document.createTreeWalker(document.body||document.documentElement,NodeFilter.SHOW_TEXT,null);
  var node;
  while((node=walker.nextNode())){{
    var text=node.nodeValue||'';
    var trimmed=text.trim();
    if(!trimmed||!Object.prototype.hasOwnProperty.call(map,trimmed))continue;
    var parent=node.parentElement;
    if(parent){{
      var tag=parent.nodeName?parent.nodeName.toUpperCase():'';
      if(tag==='SCRIPT'||tag==='STYLE'||tag==='NOSCRIPT'||tag==='TEXTAREA'||tag==='CODE'||tag==='PRE'||parent.isContentEditable)continue;
    }}
    var leading=text.slice(0,text.indexOf(trimmed));
    var trailing=text.slice(text.indexOf(trimmed)+trimmed.length);
    restore.push([node,text]);
    node.nodeValue=leading+map[trimmed]+trailing;
    changed++;
  }}
  window.__wwTranslateRestore=restore;
  window.__wwTranslatedLang={target};
  return changed;
}})()"#
    )
}

pub fn restore_script() -> &'static str {
    r#"(function(){
  if(!window.__wwTranslateRestore||!window.__wwTranslateRestore.length)return 0;
  for(var i=0;i<window.__wwTranslateRestore.length;i++){
    try{window.__wwTranslateRestore[i][0].nodeValue=window.__wwTranslateRestore[i][1];}catch(e){}
  }
  var count=window.__wwTranslateRestore.length;
  window.__wwTranslateRestore=[];
  window.__wwTranslatedLang='';
  return count;
})()"#
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_google_response() {
        let raw = r#"[[["Привет ","Hello "],["мир","world"]],null,"en"]"#;
        assert_eq!(parse_response(raw.as_bytes()).unwrap(), "Привет мир");
        let raw = r#"[["Привет, мир","en"]]"#;
        assert_eq!(parse_response(raw.as_bytes()).unwrap(), "Привет, мир");
        let raw = r#"[["привет","en"],["мир","en"]]"#;
        assert_eq!(
            parse_batch_response(raw.as_bytes(), 2).unwrap(),
            vec!["привет".to_owned(), "мир".to_owned()]
        );
    }

    #[test]
    fn splits_long_text() {
        let chunks = split_text(&"word ".repeat(500), 100);
        assert!(chunks.len() > 1);
        assert!(chunks.iter().all(|chunk| chunk.chars().count() <= 100 || chunk.split_whitespace().count() == 1));
    }
}
