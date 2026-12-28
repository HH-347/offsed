//! Makes a Word file from blocks in JSON: `make_word <blocks.json> <file.docx>`
fn main() {
    let a: Vec<String> = std::env::args().collect();
    let blocks: serde_json::Value = serde_json::from_slice(&std::fs::read(&a[1]).unwrap()).unwrap();
    let mut doc = offsed::docx::WordDoc::blank().unwrap();
    std::fs::write(&a[2], doc.save(&serde_json::json!({"type": "doc", "content": blocks})).unwrap()).unwrap();
}
