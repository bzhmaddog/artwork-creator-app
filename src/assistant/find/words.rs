//! Words searched in names and descriptions, whatever their case and accents.

/// How many of `words` are in `texts`: 0 for none.
pub fn score(words: &str, texts: &[&str]) -> usize {
    let texts: Vec<String> = texts.iter().map(|text| fold(text)).collect();
    let mut wanted: Vec<String> = split(&fold(words)).map(str::to_owned).collect();
    wanted.sort();
    wanted.dedup();
    let is_in = |word: &&String| texts.iter().any(|text| holds(text, word));
    wanted.iter().filter(is_in).count()
}

/// Whether `text` has `word`, both folded.
fn holds(text: &str, word: &str) -> bool {
    // Within a word too: "fish" in "goldfish". Short ones would be everywhere, and some scripts
    // put no space between words.
    if (word.len() >= 4 || !word.is_ascii()) && text.contains(word) {
        return true;
    }
    split(text).any(|other| {
        // A plural searched finds its singular.
        let is_singular = other.len() >= 3
            && (word.strip_prefix(other)).is_some_and(|end| ["s", "es", "x"].contains(&end));
        other.starts_with(word) || is_singular
    })
}

fn split(text: &str) -> impl Iterator<Item = &str> {
    text.split(|c: char| !c.is_alphanumeric())
        .filter(|word| !word.is_empty())
}

/// `text` in lowercase, without the accents of the Latin alphabet.
pub fn fold(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars().flat_map(char::to_lowercase) {
        let plain = match c {
            // Accents written apart, as macOS does in file names.
            '\u{300}'..='\u{36f}' => continue,
            'à'..='å' | 'ā' | 'ă' | 'ą' => 'a',
            'ç' | 'ć' | 'ĉ' | 'ċ' | 'č' => 'c',
            'ð' | 'ď' | 'đ' => 'd',
            'è'..='ë' | 'ē' | 'ĕ' | 'ė' | 'ę' | 'ě' => 'e',
            'ĝ' | 'ğ' | 'ġ' | 'ģ' => 'g',
            'ĥ' | 'ħ' => 'h',
            'ì'..='ï' | 'ĩ' | 'ī' | 'ĭ' | 'į' | 'ı' => 'i',
            'ĵ' => 'j',
            'ķ' => 'k',
            'ĺ' | 'ļ' | 'ľ' | 'ŀ' | 'ł' => 'l',
            'ñ' | 'ń' | 'ņ' | 'ň' => 'n',
            'ò'..='ö' | 'ø' | 'ō' | 'ŏ' | 'ő' => 'o',
            'ŕ' | 'ŗ' | 'ř' => 'r',
            'ś' | 'ŝ' | 'ş' | 'š' | 'ș' => 's',
            'ţ' | 'ť' | 'ŧ' | 'ț' => 't',
            'ù'..='ü' | 'ũ' | 'ū' | 'ŭ' | 'ů' | 'ű' | 'ų' => 'u',
            'ŵ' => 'w',
            'ý' | 'ÿ' | 'ŷ' => 'y',
            'ź' | 'ż' | 'ž' => 'z',
            'æ' => {
                out.push_str("ae");
                continue;
            }
            'œ' => {
                out.push_str("oe");
                continue;
            }
            'ß' => {
                out.push_str("ss");
                continue;
            }
            c => c,
        };
        out.push(plain);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn words_are_counted_whatever_their_case_and_accents() {
        let texts = ["Fish/koi_01.jpg", "Œuvre d'été"];
        for (words, expected) in [
            ("koi", 1),
            ("KOÏ fish", 2),
            ("koi koi", 1),
            ("oeuvre ete", 2),
            ("E\u{301}te\u{301}", 1),
            ("fishes", 1),
            ("dragon", 0),
            ("", 0),
            (" , ", 0),
        ] {
            assert_eq!(score(words, &texts), expected, "{words}");
        }
    }

    #[test]
    fn a_long_word_is_found_inside_another_and_a_short_one_isnt() {
        assert_eq!(score("fish", &["goldfish"]), 1);
        assert_eq!(score("art", &["party", "heart"]), 0);
        assert_eq!(score("art", &["artwork"]), 1);
        assert_eq!(score("錦鯉", &["赤い錦鯉の写真"]), 1);
    }
}
