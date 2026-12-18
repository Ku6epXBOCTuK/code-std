pub(crate) fn unquote_string(text: &str) -> Option<String> {
    let text = text.trim();
    let quote = text.chars().next()?;
    let inner = if (quote == '"' || quote == '\'') && text.len() >= 2 && text.ends_with(quote) {
        &text[1..text.len() - 1]
    } else {
        return None;
    };
    let mut value = String::new();
    let mut characters = inner.chars();
    while let Some(character) = characters.next() {
        if character != '\\' {
            value.push(character);
            continue;
        }
        match characters.next()? {
            '\\' => value.push('\\'),
            '"' => value.push('"'),
            'n' => value.push('\n'),
            'r' => value.push('\r'),
            't' => value.push('\t'),
            other => value.push(other),
        }
    }
    Some(value)
}
