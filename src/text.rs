const MAX_REASON: usize = 160;

pub fn plain(reason: &str) -> String {
    let flattened = match serde_json::from_str::<serde_json::Value>(reason) {
        Ok(value) => {
            let mut parts = Vec::new();
            collect(&value, &mut parts);
            parts.join(" ")
        }
        Err(_) => reason.to_string(),
    };
    let single_line: String = flattened
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .take(MAX_REASON)
        .collect();
    single_line.trim().to_string()
}

fn collect<'a>(value: &'a serde_json::Value, parts: &mut Vec<&'a str>) {
    match value {
        serde_json::Value::String(text) if !text.is_empty() => parts.push(text),
        serde_json::Value::Array(items) => items.iter().for_each(|item| collect(item, parts)),
        serde_json::Value::Object(map) => ["translate", "text", "with", "extra"]
            .iter()
            .filter_map(|key| map.get(*key))
            .for_each(|item| collect(item, parts)),
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn flattens_json_reasons() {
        let reason = r#"{"text":"","extra":[{"text":"You are"},{"text":"banned"}],"color":"red"}"#;
        assert_eq!(plain(reason), "You are banned");
        assert_eq!(plain("connect timeout"), "connect timeout");
    }
}
