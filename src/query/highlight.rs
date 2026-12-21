//! GQL syntax highlighting (pure, testable) + HTML rendering for the editor overlay.

pub const KEYWORDS: [&str; 24] = [
    "MATCH", "WHERE", "RETURN", "CREATE", "MERGE", "SET", "REMOVE", "DELETE", "DETACH", "ALTER",
    "DROP", "WITH", "DISTINCT", "LIMIT", "ORDER", "BY", "AS", "AND", "OR", "NOT", "OPTIONAL",
    "UNION", "CALL", "SHOW",
];

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Tok {
    Keyword,
    Label,
    Rel,
    Str,
    Num,
    Param,
    Ident,
    Punct,
    WS,
}

pub fn tokenize(sql: &str) -> Vec<(Tok, String)> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut cur_tok = Tok::Ident;
    let mut chars = sql.chars().peekable();
    let flush = |out: &mut Vec<(Tok, String)>, cur: &mut String, tok: Tok| {
        if !cur.is_empty() {
            out.push((tok, std::mem::take(cur)));
        }
    };
    while let Some(c) = chars.next() {
        match c {
            '\'' | '"' => {
                flush(&mut out, &mut cur, cur_tok);
                let mut s = String::from(c);
                for c2 in chars.by_ref() {
                    s.push(c2);
                    if c2 == c {
                        break;
                    }
                }
                out.push((Tok::Str, s));
            }
            ':' => {
                flush(&mut out, &mut cur, cur_tok);
                let mut label = String::from(":");
                while let Some(&c2) = chars.peek() {
                    if c2.is_alphanumeric() || c2 == '_' {
                        label.push(c2);
                        chars.next();
                    } else {
                        break;
                    }
                }
                out.push((Tok::Label, label));
            }
            '-' | '[' | ']' => {
                flush(&mut out, &mut cur, cur_tok);
                out.push((Tok::Punct, c.to_string()));
            }
            '$' => {
                flush(&mut out, &mut cur, cur_tok);
                let mut p = String::from("$");
                while let Some(&c2) = chars.peek() {
                    if c2.is_alphanumeric() || c2 == '_' {
                        p.push(c2);
                        chars.next();
                    } else {
                        break;
                    }
                }
                out.push((Tok::Param, p));
            }
            c if c.is_alphanumeric() || c == '_' => {
                if cur.is_empty() {
                    cur_tok = Tok::Ident;
                }
                cur.push(c);
                if cur.to_uppercase() != cur || !KEYWORDS.contains(&cur.to_uppercase().as_str()) {
                    // decide only at token end
                }
            }
            c if c.is_whitespace() => {
                flush(&mut out, &mut cur, cur_tok);
                let mut w = String::from(c);
                while let Some(&c2) = chars.peek() {
                    if c2.is_whitespace() {
                        w.push(c2);
                        chars.next();
                    } else {
                        break;
                    }
                }
                out.push((Tok::WS, w));
            }
            c => {
                flush(&mut out, &mut cur, cur_tok);
                out.push((Tok::Punct, c.to_string()));
            }
        }
    }
    // Keyword decision at the end of each ident token: before that we would have to
    // reclassify tokens afterwards — simpler: a second pass over out.
    flush(&mut out, &mut cur, cur_tok);
    for t in out.iter_mut() {
        if t.0 == Tok::Ident && KEYWORDS.contains(&t.1.to_uppercase().as_str()) {
            t.0 = Tok::Keyword;
        }
    }
    out
}

pub fn highlight_html(sql: &str) -> String {
    let mut html = String::new();
    for (tok, text) in tokenize(sql) {
        let class = match tok {
            Tok::Keyword => "tok-kw",
            Tok::Label => "tok-label",
            Tok::Rel => "tok-rel",
            Tok::Str => "tok-str",
            Tok::Num => "tok-num",
            Tok::Param => "tok-param",
            Tok::Ident => "tok-ident",
            Tok::Punct => "tok-punct",
            Tok::WS => "",
        };
        let esc = crate::db::client::json_escape(&text)
            .replace('"', "&quot;")
            .replace('<', "&lt;")
            .replace('>', "&gt;");
        if class.is_empty() {
            html.push_str(&esc);
        } else {
            html.push_str(&format!("<span class=\"{class}\">{esc}</span>"));
        }
    }
    html
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keywords_labels_strings() {
        let toks = tokenize("MATCH (n:Person) WHERE n.name = 'x' RETURN n LIMIT 10");
        let kw: Vec<&str> = toks
            .iter()
            .filter(|t| t.0 == Tok::Keyword)
            .map(|t| t.1.as_str())
            .collect();
        assert!(kw.contains(&"MATCH") && kw.contains(&"WHERE") && kw.contains(&"RETURN") && kw.contains(&"LIMIT"));
        assert!(toks.iter().any(|t| t.0 == Tok::Label && t.1 == ":Person"));
        assert!(toks.iter().any(|t| t.0 == Tok::Str && t.1 == "'x'"));
        // string content must not be a keyword
        let toks2 = tokenize("MATCH (n) WHERE n.a = 'DELETE' RETURN n");
        assert!(!toks2.iter().any(|t| t.0 == Tok::Keyword && t.1 == "DELETE"));
    }

    #[test]
    fn html_escapes() {
        let h = highlight_html("MATCH (n) RETURN n < 5");
        assert!(h.contains("&lt;"));
        assert!(h.contains("tok-kw"));
    }
}
