pub fn quote_ident(name: &str) -> String {
    let mut s = String::with_capacity(name.len() + 2);
    s.push('"');
    for c in name.chars() { if c == '"' { s.push('"'); } s.push(c); }
    s.push('"');
    s
}
