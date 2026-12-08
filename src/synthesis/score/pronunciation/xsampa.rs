pub(in crate::synthesis) fn transcribe(token: &str, class: &str) -> Option<Vec<String>> {
    if !token.is_ascii() || token.is_empty() {
        return None;
    }
    let mut rest = token;
    let mut atoms = Vec::<String>::new();
    while !rest.is_empty() {
        let mark = [
            ("_h", "ʰ"),
            ("_o", "̞"),
            ("_r", "̝"),
            ("_-", "̠"),
            ("_+", "̟"),
            ("_j", "ʲ"),
            ("_w", "ʷ"),
            ("_G", "ˠ"),
            ("_?\\", "ˤ"),
            ("_0", "̥"),
            ("_v", "̬"),
            ("_n", "ⁿ"),
            ("_l", "ˡ"),
            ("_=", "̩"),
            ("_~", "̃"),
            ("_>", "ʼ"),
            ("_^", "̯"),
            ("_:", "ː"),
            (":", "ː"),
            ("~", "̃"),
            ("=", "̩"),
            ("\u{60}", "˞"),
        ];
        if let Some((key, value)) = mark.iter().find(|(key, _)| rest.starts_with(key)) {
            atoms.last_mut()?.push_str(value);
            rest = &rest[key.len()..];
            continue;
        }
        let split = [
            ("r\\\u{60}", "ɻ"),
            ("J\\", "ɟ"),
            ("G\\", "ɢ"),
            ("N\\", "ɴ"),
            ("R\\", "ʀ"),
            ("s\\", "ɕ"),
            ("z\\", "ʑ"),
            ("l\\", "ɺ"),
            ("r\\", "ɹ"),
            ("j\\", "ʝ"),
            ("x\\", "ɧ"),
            ("h\\", "ɦ"),
            ("M\\", "ɰ"),
            ("L\\", "ʟ"),
            ("B\\", "ʙ"),
            ("H\\", "ʜ"),
            ("?\\", "ʕ"),
            ("<\\", "ʢ"),
            (">\\", "ʡ"),
            ("3\\", "ɞ"),
            ("@\\", "ɘ"),
            ("p\\", "ɸ"),
            ("v\\", "ʋ"),
            ("n\u{60}", "ɳ"),
            ("t\u{60}", "ʈ"),
            ("d\u{60}", "ɖ"),
            ("s\u{60}", "ʂ"),
            ("z\u{60}", "ʐ"),
            ("l\u{60}", "ɭ"),
            ("r\u{60}", "ɽ"),
        ];
        if let Some((key, value)) = split.iter().find(|(key, _)| rest.starts_with(key)) {
            atoms.push((*value).into());
            rest = &rest[key.len()..];
            continue;
        }
        let ch = rest.as_bytes()[0] as char;
        rest = &rest[1..];
        let ipa = match ch {
            'A' => 'ɑ',
            'B' => 'β',
            'C' => 'ç',
            'D' => 'ð',
            'E' => 'ɛ',
            'F' => 'ɱ',
            'G' => 'ɣ',
            'H' => 'ɥ',
            'I' => 'ɪ',
            'J' => 'ɲ',
            'K' => 'ɬ',
            'L' => 'ʎ',
            'M' => 'ɯ',
            'N' => 'ŋ',
            'O' => 'ɔ',
            'P' => 'ʋ',
            'Q' => 'ɒ',
            'R' => 'ʁ',
            'S' => 'ʃ',
            'T' => 'θ',
            'U' => 'ʊ',
            'V' => 'ʌ',
            'W' => 'ʍ',
            'X' => 'χ',
            'Y' => 'ʏ',
            'Z' => 'ʒ',
            '1' => 'ɨ',
            '2' => 'ø',
            '3' => 'ɜ',
            '4' => 'ɾ',
            '5' => 'ɫ',
            '6' => 'ɐ',
            '7' => 'ɤ',
            '8' => 'ɵ',
            '9' => 'œ',
            '@' => 'ə',
            '{' => 'æ',
            '}' => 'ʉ',
            '&' => 'ɶ',
            '?' => 'ʔ',
            'g' => 'ɡ',
            _ if ch.is_ascii_lowercase() => ch,
            _ => return None,
        };
        atoms.push(ipa.to_string());
    }
    if class == "affricate" && atoms.len() == 2 {
        return Some(vec![atoms.join("͡")]);
    }
    Some(atoms)
}
