//! What people fill in on a form: content controls (`w:sdt`) and the older form
//! fields (`w:fldChar` with `w:ffData`). Each is one piece in the text of the
//! editor: its XML, what kind it is and what it says now. `set` puts something
//! else in it.

use super::{on, val};
use crate::xml::{self, El, Node};
use anyhow::{Result, anyhow};
use serde_json::{Value, json};

/// The elements in a control's XML.
fn pieces(x: &str) -> Result<Vec<El>> {
    let w = xml::parse_fragment(&format!("<x>{x}</x>"))?;
    Ok(w.elements().cloned().collect())
}

fn xml_of(els: &[El]) -> String {
    els.iter().map(El::to_xml).collect()
}

/// Only text, tabs and line breaks?
fn plain(r: &El) -> bool {
    matches!(r.name.as_str(), "w:bookmarkStart" | "w:bookmarkEnd")
        || r.name == "w:r"
            && r.elements().all(|c| {
                matches!(
                    c.name.as_str(),
                    "w:rPr"
                        | "w:t"
                        | "w:tab"
                        | "w:br"
                        | "w:cr"
                        | "w:sym"
                        | "w:lastRenderedPageBreak"
                )
            })
}

fn say<'a>(runs: impl Iterator<Item = &'a El>) -> String {
    let mut s = String::new();
    for c in runs.flat_map(|r| r.elements()) {
        match c.name.as_str() {
            "w:t" => s.push_str(&c.text()),
            "w:tab" => s.push('\t'),
            "w:br" | "w:cr" => s.push('\n'),
            "w:sym" => s.push_str(super::symbol(c)),
            _ => {}
        }
    }
    s
}

/// A control as the attributes of a `control` node, if it is one people fill in.
pub(super) fn read(els: &[&El]) -> Option<Value> {
    let mut v = match els {
        [e] if e.name == "w:sdt" => read_sdt(e)?,
        _ => read_field(els)?,
    };
    v["xml"] = json!(els.iter().map(|e| e.to_xml()).collect::<String>());
    Some(v)
}

fn read_sdt(e: &El) -> Option<Value> {
    let pr = e.child("w:sdtPr")?;
    let content = e.child("w:sdtContent")?;
    if !content.elements().all(plain) {
        return None;
    }
    // building blocks, pictures, formulas, citations: not something to type in
    if [
        "w:docPartObj",
        "w:docPartList",
        "w:picture",
        "w:equation",
        "w:citation",
        "w:bibliography",
        "w:group",
    ]
    .iter()
    .any(|k| pr.child(k).is_some())
    {
        return None;
    }
    let locked =
        val(pr.child("w:lock")).is_some_and(|l| l == "contentLocked" || l == "sdtContentLocked");
    let list = pr
        .child("w:dropDownList")
        .or_else(|| pr.child("w:comboBox"));
    let check = pr.child("w14:checkbox");
    let mut v = json!({
        "kind": if check.is_some() { "check" } else if list.is_some() { "list" } else if pr.child("w:date").is_some() { "date" } else { "text" },
        "label": say(content.elements()),
        "empty": pr.child("w:showingPlcHdr").is_some_and(on),
        "locked": locked,
        "title": val(pr.child("w:alias")).unwrap_or_default(),
    });
    if let Some(l) = list {
        v["options"] = options(l.elements().filter(|i| i.name == "w:listItem").map(|i| {
            i.attr("w:displayText")
                .or_else(|| i.attr("w:value"))
                .unwrap_or_default()
                .to_string()
        }));
        v["free"] = json!(l.name == "w:comboBox");
    }
    if let Some(c) = check {
        v["on"] = json!(
            c.child("w14:checked")
                .is_some_and(|c| matches!(c.attr("w14:val"), Some("1" | "true")))
        );
    }
    if let Some(d) = pr.child("w:date") {
        v["format"] = json!(val(d.child("w:dateFormat")).unwrap_or_default());
        v["lang"] = json!(val(d.child("w:lid")).unwrap_or_default());
        v["date"] = json!(
            d.attr("w:fullDate")
                .and_then(|d| d.get(..10))
                .unwrap_or_default()
        );
    }
    if let Some(t) = pr.child("w:text") {
        v["lines"] = json!(matches!(t.attr("w:multiLine"), Some("1" | "true")));
    }
    Some(v)
}

fn options(list: impl Iterator<Item = String>) -> Value {
    json!(list.filter(|s| !s.is_empty()).collect::<Vec<_>>())
}

fn field_char(r: &El, kind: &str) -> bool {
    r.elements()
        .any(|c| c.name == "w:fldChar" && c.attr("w:fldCharType") == Some(kind))
}

/// The runs that show the result of a field: between "separate" and "end".
fn result(els: &[El]) -> Option<(usize, usize)> {
    let a = els.iter().position(|r| field_char(r, "separate"))?;
    let b = els.iter().rposition(|r| field_char(r, "end"))?;
    (a < b).then_some((a + 1, b))
}

/// A name Word gave the field, like "Text12".
fn given(name: &str) -> bool {
    ["Text", "Check", "Dropdown"].iter().any(|k| {
        name.strip_prefix(k)
            .is_some_and(|n| n.bytes().all(|b| b.is_ascii_digit()))
    })
}

fn read_field(els: &[&El]) -> Option<Value> {
    let data = els
        .first()?
        .elements()
        .find(|c| c.name == "w:fldChar")?
        .child("w:ffData")?;
    let mut v = json!({
        "title": val(data.child("w:statusText")).or_else(|| val(data.child("w:name")).filter(|n| !given(n))).unwrap_or_default(),
        "locked": data.child("w:enabled").is_some_and(|e| !on(e)),
    });
    if let Some(c) = data.child("w:checkBox") {
        let set = c
            .child("w:checked")
            .or_else(|| c.child("w:default"))
            .is_some_and(on);
        v["kind"] = json!("check");
        v["on"] = json!(set);
        v["label"] = json!(if set { "☒" } else { "☐" });
    } else if let Some(l) = data.child("w:ddList") {
        let list: Vec<String> = l
            .elements()
            .filter(|e| e.name == "w:listEntry")
            .filter_map(|e| val(Some(e)))
            .collect();
        let n = val(l.child("w:result"))
            .or_else(|| val(l.child("w:default")))
            .and_then(|v| v.parse::<usize>().ok())
            .unwrap_or(0);
        v["kind"] = json!("list");
        v["label"] = json!(list.get(n).cloned().unwrap_or_default());
        v["options"] = json!(list);
    } else {
        let own: Vec<El> = els.iter().map(|e| (*e).clone()).collect();
        let (a, b) = result(&own)?;
        if !own[a..b].iter().all(plain) {
            return None;
        }
        let label = say(own[a..b].iter());
        v["kind"] = json!("text");
        // Word fills an empty one with wide spaces
        v["empty"] = json!(label.trim().is_empty());
        v["label"] = json!(label);
        v["max"] = json!(
            data.child("w:textInput")
                .and_then(|t| val(t.child("w:maxLength")))
                .and_then(|v| v.parse::<i64>().ok())
                .filter(|n| *n > 0)
        );
    }
    Some(v)
}

/// A run with this text, in the look of `like`.
fn run(text: &str, like: Option<&El>) -> El {
    let mut r = El::new("w:r");
    if let Some(p) = like {
        r.children.push(Node::El(p.clone()));
    }
    for (n, line) in text.split('\n').enumerate() {
        if n > 0 {
            r.children.push(Node::El(El::new("w:br")));
        }
        let mut t = El::new("w:t").with_attr("xml:space", "preserve");
        t.children.push(Node::Text(line.to_string()));
        r.children.push(Node::El(t));
    }
    r
}

/// Put `value` in a control: `{"text"}` for text, lists and dates (with
/// `{"date": "2026-12-23"}`), `{"on"}` for check boxes. Gives its new node.
pub fn set(x: &str, value: &Value) -> Result<Value> {
    let mut els = pieces(x)?;
    if els.len() == 1 && els[0].name == "w:sdt" {
        set_sdt(&mut els[0], value)?;
    } else {
        set_field(&mut els, value)?;
    }
    let again = pieces(&xml_of(&els))?;
    super::control(&again.iter().collect::<Vec<_>>(), &Vec::new())
        .ok_or_else(|| anyhow!("this control cannot be filled in here"))
}

fn set_sdt(e: &mut El, value: &Value) -> Result<()> {
    let bad = || anyhow!("this control has no content");
    let was = e
        .child("w:sdtContent")
        .ok_or_else(bad)?
        .elements()
        .find_map(|r| r.child("w:rPr"))
        .cloned();
    let pr = e.child_mut("w:sdtPr").ok_or_else(bad)?;
    let empty = pr.child("w:showingPlcHdr").is_some();
    // what a person types stays: Word would put the bound value back
    pr.remove_children("w:showingPlcHdr");
    pr.remove_children("w:dataBinding");
    pr.remove_children("w15:dataBinding");
    let own = pr.child("w:rPr").cloned();
    let mut look = if empty { own.or(was) } else { was.or(own) };
    if empty && let Some(l) = &mut look {
        // the grey of "click here to enter text"
        l.remove_children("w:rStyle");
        if l.children.is_empty() {
            look = None;
        }
    }
    let text = if let Some(c) = pr.child_mut("w14:checkbox") {
        let on = value["on"] == true;
        if c.child("w14:checked").is_none() {
            c.children.insert(0, Node::El(El::new("w14:checked")));
        }
        c.child_mut("w14:checked")
            .unwrap()
            .set_attr("w14:val", if on { "1" } else { "0" });
        let state = c.child(if on {
            "w14:checkedState"
        } else {
            "w14:uncheckedState"
        });
        let code = state
            .and_then(|s| s.attr("w14:val"))
            .and_then(|v| u32::from_str_radix(v, 16).ok());
        let font = state
            .and_then(|s| s.attr("w14:font"))
            .unwrap_or("MS Gothic")
            .to_string();
        let mut l = look.take().unwrap_or_else(|| El::new("w:rPr"));
        l.remove_children("w:rFonts");
        let at = usize::from(l.child("w:rStyle").is_some());
        let mut f = El::new("w:rFonts");
        for k in ["w:ascii", "w:eastAsia", "w:hAnsi"] {
            f.set_attr(k, &font);
        }
        f.set_attr("w:hint", "eastAsia");
        l.children.insert(at, Node::El(f));
        look = Some(l);
        code.and_then(char::from_u32)
            .unwrap_or(if on { '☒' } else { '☐' })
            .to_string()
    } else {
        value["text"].as_str().unwrap_or_default().to_string()
    };
    if let (Some(d), Some(day)) = (pr.child_mut("w:date"), value["date"].as_str()) {
        if day.is_empty() {
            d.remove_attr("w:fullDate");
        } else {
            d.set_attr("w:fullDate", &format!("{day}T00:00:00Z"));
        }
    }
    let content = e.child_mut("w:sdtContent").ok_or_else(bad)?;
    content.children = vec![Node::El(run(&text, look.as_ref()))];
    Ok(())
}

fn set_field(els: &mut Vec<El>, value: &Value) -> Result<()> {
    let bad = || anyhow!("this is not a form field");
    let look = els.iter().find_map(|r| r.child("w:rPr")).cloned();
    let data = els
        .first_mut()
        .and_then(|r| r.child_mut("w:fldChar"))
        .and_then(|c| c.child_mut("w:ffData"))
        .ok_or_else(bad)?;
    if let Some(c) = data.child_mut("w:checkBox") {
        c.remove_children("w:checked");
        let mut e = El::new("w:checked");
        if value["on"] != true {
            e.set_attr("w:val", "0");
        }
        c.children.push(Node::El(e));
        return Ok(());
    }
    let text = value["text"].as_str().unwrap_or_default();
    if let Some(l) = data.child_mut("w:ddList") {
        let n = l
            .elements()
            .filter(|e| e.name == "w:listEntry")
            .position(|e| e.attr("w:val") == Some(text))
            .ok_or_else(bad)?;
        l.remove_children("w:result");
        l.children.insert(
            0,
            Node::El(El::new("w:result").with_attr("w:val", &n.to_string())),
        );
        return Ok(());
    }
    let (a, b) = result(els).ok_or_else(bad)?;
    let look = els[a..b]
        .iter()
        .find_map(|r| r.child("w:rPr"))
        .cloned()
        .or(look);
    let text = if text.is_empty() {
        "\u{2002}".repeat(5)
    } else {
        text.to_string()
    };
    let mut new = vec![run(&text, look.as_ref())];
    // bookmarks stay
    new.extend(els[a..b].iter().filter(|e| e.name != "w:r").cloned());
    els.splice(a..b, new);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sdt(pr: &str, content: &str) -> String {
        format!("<w:sdt><w:sdtPr>{pr}</w:sdtPr><w:sdtContent>{content}</w:sdtContent></w:sdt>")
    }
    /// The attributes after filling in, with those of `info` next to the others.
    fn set(x: &str, value: &Value) -> Result<Value> {
        let mut a = super::set(x, value)?["attrs"].take();
        let info = a["info"].take();
        a.as_object_mut()
            .unwrap()
            .extend(info.as_object().unwrap().clone());
        Ok(a)
    }
    fn info(x: &str) -> Value {
        let p = pieces(x).unwrap();
        read(&p.iter().collect::<Vec<_>>()).unwrap()
    }

    #[test]
    fn text_replaces_the_hint() {
        let x = sdt(
            r#"<w:alias w:val="Name"/><w:rPr><w:b/></w:rPr><w:showingPlcHdr/><w:dataBinding w:xpath="/a"/><w:text/>"#,
            r#"<w:r><w:rPr><w:rStyle w:val="PlaceholderText"/></w:rPr><w:t>Click here</w:t></w:r>"#,
        );
        let v = info(&x);
        assert_eq!(
            (
                v["kind"].as_str(),
                v["empty"].as_bool(),
                v["title"].as_str()
            ),
            (Some("text"), Some(true), Some("Name"))
        );
        let v = set(&x, &json!({"text": "Li & Ming"})).unwrap();
        assert_eq!(
            (v["label"].as_str(), v["empty"].as_bool()),
            (Some("Li & Ming"), Some(false))
        );
        let x = v["xml"].as_str().unwrap();
        assert!(x.contains(r#"<w:sdtContent><w:r><w:rPr><w:b/></w:rPr><w:t xml:space="preserve">Li &amp; Ming</w:t></w:r></w:sdtContent>"#), "{x}");
        assert!(
            !x.contains("dataBinding") && !x.contains("showingPlcHdr"),
            "{x}"
        );
    }

    #[test]
    fn boxes_lists_and_dates() {
        let x = sdt(
            r#"<w14:checkbox><w14:checked w14:val="0"/><w14:checkedState w14:val="2612" w14:font="MS Gothic"/><w14:uncheckedState w14:val="2610" w14:font="MS Gothic"/></w14:checkbox>"#,
            "<w:r><w:t>☐</w:t></w:r>",
        );
        let v = set(&x, &json!({"on": true})).unwrap();
        assert_eq!(
            (v["on"].as_bool(), v["label"].as_str()),
            (Some(true), Some("☒"))
        );
        let x = sdt(
            r#"<w:showingPlcHdr/><w:dropDownList><w:listItem w:value="Choose"/><w:listItem w:displayText="红" w:value="r"/></w:dropDownList>"#,
            "<w:r><w:t>Choose</w:t></w:r>",
        );
        assert_eq!(info(&x)["options"], json!(["Choose", "红"]));
        assert_eq!(set(&x, &json!({"text": "红"})).unwrap()["label"], "红");
        let x = sdt(
            r#"<w:date><w:dateFormat w:val="yyyy/M/d"/><w:lid w:val="zh-CN"/></w:date>"#,
            "<w:r><w:t>?</w:t></w:r>",
        );
        let v = set(&x, &json!({"text": "2026/12/23", "date": "2026-12-23"})).unwrap();
        assert_eq!(
            (v["date"].as_str(), v["label"].as_str()),
            (Some("2026-12-23"), Some("2026/12/23"))
        );
        // a control with a picture or a formula in it is not for typing
        assert!(read(&[&xml::parse_fragment(&sdt("<w:picture/>", "<w:r/>")).unwrap()]).is_none());
    }

    #[test]
    fn older_form_fields() {
        let field = |data: &str, instr: &str, result: &str| {
            format!(
                r#"<w:r><w:fldChar w:fldCharType="begin"><w:ffData><w:name w:val="F1"/><w:enabled/>{data}</w:ffData></w:fldChar></w:r><w:r><w:instrText> {instr} </w:instrText></w:r>{result}<w:r><w:fldChar w:fldCharType="end"/></w:r>"#
            )
        };
        let x = field(
            "<w:checkBox><w:sizeAuto/><w:default w:val=\"0\"/></w:checkBox>",
            "FORMCHECKBOX",
            "",
        );
        assert_eq!(info(&x)["on"], false);
        let v = set(&x, &json!({"on": true})).unwrap();
        assert_eq!(
            (v["on"].as_bool(), v["label"].as_str()),
            (Some(true), Some("☒"))
        );
        assert!(v["xml"].as_str().unwrap().contains("<w:checked/>"));
        assert_eq!(
            set(v["xml"].as_str().unwrap(), &json!({"on": false})).unwrap()["on"],
            false
        );

        let x = field(
            r#"<w:ddList><w:listEntry w:val="A"/><w:listEntry w:val="B"/></w:ddList>"#,
            "FORMDROPDOWN",
            "",
        );
        assert_eq!(info(&x)["label"], "A");
        assert_eq!(set(&x, &json!({"text": "B"})).unwrap()["label"], "B");

        let sep = r#"<w:r><w:fldChar w:fldCharType="separate"/></w:r><w:r><w:rPr><w:noProof/></w:rPr><w:t>     </w:t></w:r><w:r><w:t> </w:t></w:r>"#;
        let x = field(
            "<w:textInput><w:maxLength w:val=\"9\"/></w:textInput>",
            "FORMTEXT",
            sep,
        );
        let v = info(&x);
        assert_eq!(
            (v["kind"].as_str(), v["empty"].as_bool(), v["max"].as_i64()),
            (Some("text"), Some(true), Some(9))
        );
        let v = set(&x, &json!({"text": "Tan"})).unwrap();
        assert_eq!(
            (v["label"].as_str(), v["empty"].as_bool()),
            (Some("Tan"), Some(false))
        );
        assert!(
            v["xml"]
                .as_str()
                .unwrap()
                .contains("<w:rPr><w:noProof/></w:rPr><w:t xml:space=\"preserve\">Tan</w:t>")
        );
    }
}
