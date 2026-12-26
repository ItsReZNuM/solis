//! Aramada eşleşme puanı.

/// Satır sonları ve art arda boşluklar tek boşluk olur.
pub fn one_line(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Büyük küçük harf ve Türkçe işaret farkını kaldırır: "Çalışma" → "calisma".
pub fn fold(text: &str) -> String {
    text.chars()
        .filter_map(|c| match c {
            'I' | 'İ' | 'ı' => Some('i'),
            'ş' | 'Ş' => Some('s'),
            'ğ' | 'Ğ' => Some('g'),
            'ü' | 'Ü' | 'û' => Some('u'),
            'ö' | 'Ö' => Some('o'),
            'ç' | 'Ç' => Some('c'),
            'â' | 'Â' => Some('a'),
            // "i̇" gibi ayrı yazılmış nokta.
            '\u{307}' => None,
            _ => c.to_lowercase().next(),
        })
        .collect()
}

/// `query` ve `name` önceden `fold` edilmiş olmalı. Büyük puan daha iyi.
pub fn score(query: &str, name: &str) -> Option<u32> {
    let query = query.trim();
    if query.is_empty() {
        return None;
    }
    // Kısa ad, aynı türden eşleşmede önce gelir.
    let short = 40u32.saturating_sub(name.chars().count() as u32);
    if name == query {
        return Some(1000);
    }
    if name.starts_with(query) {
        return Some(800 + short);
    }
    let words: Vec<&str> = name.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).collect();
    if words.iter().any(|w| w.starts_with(query)) || name.match_indices(query).any(|(i, _)| starts_word(name, i)) {
        return Some(600 + short);
    }
    // "vs code" → "Visual Studio Code": her parça sıradaki bir kelimeyi başlatır.
    let mut rest = words.iter();
    if query.contains(' ') && query.split_whitespace().all(|part| rest.any(|w| w.starts_with(part))) {
        return Some(500 + short);
    }
    let initials: String = words.iter().filter_map(|w| w.chars().next()).collect();
    if query.chars().count() >= 2 && initials.contains(&query.replace(' ', "")) {
        return Some(450 + short);
    }
    if query.chars().count() >= 2 && name.contains(query) {
        return Some(300 + short);
    }
    // Harfler sırayla geçiyor: "wrd" → "word". İlk harf bir kelimenin başında olmalı.
    let first = query.chars().next()?;
    if query.chars().count() >= 3 && words.iter().any(|w| w.starts_with(first) && in_order(query, w)) {
        return Some(100 + short);
    }
    None
}

fn starts_word(name: &str, at: usize) -> bool {
    name[..at].chars().next_back().is_none_or(|c| !c.is_alphanumeric())
}

fn in_order(query: &str, word: &str) -> bool {
    let mut letters = word.chars();
    query.chars().all(|q| letters.any(|c| c == q))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(query: &str, name: &str) -> Option<u32> {
        score(&fold(query), &fold(name))
    }

    #[test]
    fn turkish_letters_do_not_matter() {
        assert_eq!(fold("İŞLEM Iğdır"), "islem igdir");
        assert_eq!(s("hesap mak", "Hesap Makinesi"), s("HESAP MAK", "Hesap Makinesi"));
        assert!(s("gorev", "Görev Yöneticisi").is_some());
    }

    #[test]
    fn better_matches_rank_higher() {
        let ranked = [s("word", "Word"), s("word", "WordPad"), s("word", "Microsoft Word"), s("word", "Passwords")];
        assert!(ranked.windows(2).all(|w| w[0] > w[1]), "{ranked:?}");
    }

    /// Bardaki yazı tek satırdır; ikinci satır yazıyı yukarı iter.
    #[test]
    fn titles_with_line_breaks_become_one_line() {
        assert_eq!(one_line("You choose what\r\n\n goes on it.  "), "You choose what goes on it.");
        assert_eq!(one_line("Tek satır"), "Tek satır");
    }

    #[test]
    fn initials_and_word_parts_match() {
        assert!(s("vsc", "Visual Studio Code").is_some());
        assert!(s("vis code", "Visual Studio Code").is_some());
        assert!(s("opr", "Opera GX").is_some());
    }

    #[test]
    fn unrelated_names_do_not_match() {
        assert_eq!(s("word", "Steam"), None);
        assert_eq!(s("e", "Steam"), None);
        assert_eq!(s("", "Steam"), None);
    }
}
