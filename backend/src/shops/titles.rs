//! One spelling for the titles of the catalog and the shops (1.6.2). IGDB writes "Ghostrunner II: Brutal Edition", Eneba
//! "Ghostrunner 2 Brutal Edition"; [`match_key`] is the same for both. The rules were checked against every Xbox product
//! of Eneba and Driffle (about 26,000 names): they only bring names of the same product together. What may be another
//! product ("Deluxe" and "Digital Deluxe Edition") is no part of it, see [`near_names`].

use super::title_key;
use unicode_normalization::UnicodeNormalization;

/// Roman numerals in titles. Not "x", which is a letter as often as a number ("Mortal Kombat X", "Mega Man X").
const ROMAN: [(&str, &str); 17] = [
    ("ii", "2"),
    ("iii", "3"),
    ("iv", "4"),
    ("v", "5"),
    ("vi", "6"),
    ("vii", "7"),
    ("viii", "8"),
    ("ix", "9"),
    ("xi", "11"),
    ("xii", "12"),
    ("xiii", "13"),
    ("xiv", "14"),
    ("xv", "15"),
    ("xvi", "16"),
    ("xvii", "17"),
    ("xviii", "18"),
    ("xix", "19"),
];

/// Names in front of a title that one side leaves out ("EA Sports Madden NFL 25", "Tom Clancy's Ghost Recon Breakpoint").
const PUBLISHERS: [&[&str]; 5] = [
    &["ea", "sports"],
    &["tom", "clancy", "s"],
    &["tom", "clancys"],
    &["sid", "meier", "s"],
    &["sid", "meiers"],
];

/// Roman numerals as digits. Not in "Modern Warfare": "Modern Warfare 3" is the game of 2011 and "Modern Warfare III" the one
/// of 2023, only the numeral tells them apart. The shops mix them up, so the other one is a [`near_names`].
fn count(words: &mut [String]) {
    for i in 0..words.len() {
        if i >= 2 && words[i - 2] == "modern" && words[i - 1] == "warfare" {
            continue;
        }
        if let Some((_, digits)) = ROMAN.iter().find(|(roman, _)| *roman == words[i]) {
            words[i] = (*digits).to_owned();
        }
    }
}

/// Lower case words without accents and signs, Roman numerals as digits ([`count`]): "Ragnarök™ II" is "ragnarok 2".
pub(super) fn words(title: &str) -> Vec<String> {
    let mut words = plain(title);
    count(&mut words);
    words
}

/// Whether two titles of one [`match_key`] also write their numbers alike, "II" and "II".
pub(crate) fn written_alike(a: &str, b: &str) -> bool {
    let numbers = |title: &str| -> Vec<String> {
        plain(title)
            .into_iter()
            .filter(|word| {
                ROMAN
                    .iter()
                    .any(|(roman, digits)| roman == word || digits == word)
            })
            .collect()
    };
    numbers(a) == numbers(b)
}

/// Lower case words without accents and signs.
fn plain(title: &str) -> Vec<String> {
    let mut plain = String::with_capacity(title.len());
    for c in title.chars() {
        match c {
            // Before the normalization, which spells them out ("TM").
            '™' | '®' | '©' | '℠' => plain.push(' '),
            'ß' => plain.push_str("ss"),
            'æ' | 'Æ' => plain.push_str("ae"),
            'œ' | 'Œ' => plain.push_str("oe"),
            'ø' | 'Ø' => plain.push('o'),
            'ł' | 'Ł' => plain.push('l'),
            _ if c.is_ascii() => plain.push(c),
            _ => plain.extend(
                std::iter::once(c)
                    .nfkd()
                    .filter(|c| !('\u{300}'..='\u{36f}').contains(c)),
            ),
        }
    }
    title_key(&plain)
        .split(' ')
        .filter(|word| !word.is_empty())
        .map(str::to_owned)
        .collect()
}

/// The words of a title in the spelling of [`words`], each with the place it ends at in the title.
pub(super) fn spans(title: &str) -> Vec<(String, usize)> {
    let (mut words, mut ends) = (vec![], vec![]);
    let mut start = None;
    for (at, c) in title
        .char_indices()
        .chain(std::iter::once((title.len(), ' ')))
    {
        match start {
            None if c.is_alphanumeric() => start = Some(at),
            Some(from) if !c.is_alphanumeric() => {
                words.push(plain(&title[from..at]).concat());
                ends.push(at);
                start = None;
            }
            _ => {}
        }
    }
    count(&mut words);
    words.into_iter().zip(ends).collect()
}

/// The title with its numbers written the other way, "II" as "2" and "2" as "II"; `None` without such a number.
pub(super) fn other_numbers(title: &str) -> Option<String> {
    let mut other = String::with_capacity(title.len());
    let mut from = 0;
    let mut changed = false;
    for (_, end) in spans(title) {
        let word = title[from..end].trim_start_matches(|c: char| !c.is_alphanumeric());
        other.push_str(&title[from..end - word.len()]);
        let lower = word.to_lowercase();
        match ROMAN
            .iter()
            .find(|(roman, digits)| *roman == lower || *digits == word)
        {
            Some((roman, digits)) => {
                changed = true;
                if *digits == word {
                    other.push_str(&roman.to_uppercase());
                } else {
                    other.push_str(digits);
                }
            }
            None => other.push_str(word),
        }
        from = end;
    }
    other.push_str(&title[from..]);
    changed.then_some(other)
}

/// [`words`] without what the shops write differently: "and" (also "&" and "+"), a publisher in front, "Game of the Year"
/// for "GOTY", "I & II" for "1 & 2".
pub(crate) fn match_words(title: &str) -> Vec<String> {
    let mut words = words(title);
    for i in 0..words.len().saturating_sub(3) {
        if words[i..].starts_with(&["game", "of", "the", "year"].map(String::from)) {
            words.splice(i..i + 4, ["goty".to_owned()]);
            break;
        }
    }
    if words.len() > 1 {
        words.retain(|word| word != "and");
    }
    for i in 1..words.len() {
        if words[i] == "2" && words[i - 1] == "i" {
            words[i - 1] = "1".into();
        }
    }
    if let Some(publisher) = PUBLISHERS.iter().find(|publisher| {
        words.len() > publisher.len() && publisher.iter().zip(&words).all(|(a, b)| a == b)
    }) {
        words.drain(..publisher.len());
    }
    words
}

/// The key two spellings of one title share: [`match_words`] without spaces, so "Assassin's" is "assassins",
/// "S.T.A.L.K.E.R." is "stalker" and "40,000" is "40000". A key of a key is the key itself.
pub(crate) fn match_key(title: &str) -> String {
    match_words(title).concat()
}

/// Names that usually mean the same product but not always (with or without "Digital", "Edition", "The", and the
/// "Cross-Gen Edition" or "Bundle" some games are only sold as). A product found under one of them waits for the owner on
/// the page "Prüfen", it is never confirmed automatically.
pub(crate) fn near_names(title: &str) -> Vec<String> {
    let words = match_words(title);
    if words.is_empty() {
        return vec![];
    }
    let mut names = nearby(&words);
    // The one series whose numeral is no spelling ([`count`]).
    if let Some(at) = words
        .windows(2)
        .position(|pair| pair == ["modern", "warfare"])
        && let Some(number) = words.get(at + 2)
        && let Some((roman, digits)) = ROMAN
            .iter()
            .find(|(roman, digits)| roman == number || digits == number)
    {
        let mut other = words.clone();
        other[at + 2] = if roman == number { digits } else { roman }.to_string();
        names.extend(nearby(&other));
        names.push(other);
    }
    names
        .into_iter()
        .filter(|name| !name.is_empty())
        .map(|name| name.join(" "))
        .collect()
}

fn nearby(words: &[String]) -> Vec<Vec<String>> {
    let without = |drop: &str| {
        words
            .iter()
            .filter(|word| *word != drop)
            .cloned()
            .collect::<Vec<_>>()
    };
    let mut names = vec![];
    if words.iter().any(|word| word == "digital") {
        names.push(without("digital"));
    } else if let Some(at) = words
        .iter()
        .position(|word| matches!(word.as_str(), "deluxe" | "premium" | "standard"))
    {
        let mut name = words.to_vec();
        name.insert(at, "digital".into());
        names.push(name);
    }
    if words.last().is_some_and(|word| word == "edition") {
        names.push(words[..words.len() - 1].to_vec());
    } else {
        for tail in [
            &["edition"][..],
            &["cross", "gen", "edition"],
            &["cross", "gen", "bundle"],
        ] {
            let tail: Vec<String> = tail.iter().map(|word| (*word).to_owned()).collect();
            names.push([words, &tail].concat());
        }
    }
    if words.iter().any(|word| word == "the") {
        names.push(without("the"));
    } else {
        names.push([&["the".to_owned()], words].concat());
    }
    names
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spellings_of_one_title_share_a_key() {
        for (a, b) in [
            (
                "Ghostrunner II: Brutal Edition",
                "ghostrunner 2 brutal edition",
            ),
            ("Battlefield V", "Battlefield 5"),
            (
                "Crisis Core: Final Fantasy VII Reunion",
                "crisis core final fantasy 7 reunion",
            ),
            ("DARK SOULS™ III", "dark souls 3"),
            ("Diablo® Ⅳ", "Diablo IV"),
            (
                "Far Cry 6: Game of the Year Edition",
                "far cry 6 goty edition",
            ),
            (
                "Mount & Blade II: Bannerlord",
                "mount and blade ii bannerlord",
            ),
            ("Little Nightmares I & II", "Little Nightmares 1 + 2"),
            (
                "Warhammer 40,000: Space Marine II",
                "warhammer 40000 space marine 2",
            ),
            (
                "S.T.A.L.K.E.R. 2: Heart of Chornobyl",
                "stalker 2 heart of chornobyl",
            ),
            ("Assassin’s Creed Mirage", "assassins creed mirage"),
            ("God of War Ragnarök", "god of war ragnarok"),
            ("L.A. Noire", "la noire"),
            ("DiRT Rally 2.0", "dirt rally 20"),
            ("EA SPORTS™ Madden NFL 25", "Madden NFL 25"),
            (
                "Tom Clancy's Ghost Recon Breakpoint",
                "ghost recon breakpoint",
            ),
            ("Sid Meier's Civilization VII", "civilization 7"),
        ] {
            assert_eq!(match_key(a), match_key(b), "{a} / {b}");
        }
    }

    #[test]
    fn different_products_keep_different_keys() {
        for (a, b) in [
            ("Ghostrunner", "Ghostrunner II"),
            ("Ghostrunner II", "Ghostrunner II: Brutal Edition"),
            ("Mega Man X", "Mega Man 10"),
            ("Dark Souls II", "Dark Souls III"),
            ("Forza Horizon 4", "Forza Horizon 5"),
            (
                "Hogwarts Legacy: Deluxe Edition",
                "Hogwarts Legacy: Digital Deluxe Edition",
            ),
            (
                "Elden Ring Shadow of the Erdtree",
                "Elden Ring Shadow of the Erdtree Edition",
            ),
            ("Resident Evil 4", "Resident Evil 4 Remake"),
            // The games of 2011 and 2023.
            (
                "Call of Duty: Modern Warfare 3",
                "Call of Duty: Modern Warfare III",
            ),
        ] {
            assert_ne!(match_key(a), match_key(b), "{a} / {b}");
        }
        // Nothing is left out down to an empty title.
        for title in ["And", "EA Sports", "V", "遊戲"] {
            assert!(!match_key(title).is_empty(), "{title}");
        }
        assert_eq!(match_key("™"), "");
    }

    #[test]
    fn a_key_stays_itself() {
        for title in [
            "Ghostrunner II: Brutal Edition",
            "Tom Clancy's The Division 2",
            "Fallout 4: Game of the Year Edition",
            "Warhammer 40,000: Darktide",
        ] {
            let key = match_key(title);
            assert_eq!(match_key(&key), key);
        }
    }

    #[test]
    fn numbers_change_between_both_spellings() {
        for (title, other) in [
            (
                "Ghostrunner II: Brutal Edition",
                Some("Ghostrunner 2: Brutal Edition"),
            ),
            (
                "Tony Hawk's Pro Skater 3 + 4",
                Some("Tony Hawk's Pro Skater III + IV"),
            ),
            ("Ragnarök™ V", Some("Ragnarök™ 5")),
            ("Forza Horizon", None),
            ("Mortal Kombat X", None),
        ] {
            assert_eq!(other_numbers(title).as_deref(), other, "{title}");
        }
    }

    #[test]
    fn near_names_cover_digital_edition_and_the() {
        let near = |a: &str, b: &str| near_names(a).iter().any(|n| match_key(n) == match_key(b));
        for (a, b) in [
            (
                "Baldur's Gate 3: Digital Deluxe Edition",
                "Baldur's Gate 3 Deluxe Edition",
            ),
            (
                "Baldur's Gate 3: Deluxe Edition",
                "Baldur's Gate 3 Digital Deluxe Edition",
            ),
            (
                "Mortal Kombat 11 Ultimate",
                "Mortal Kombat 11 Ultimate Edition",
            ),
            (
                "Mortal Kombat 11 Ultimate Edition",
                "Mortal Kombat 11 Ultimate",
            ),
            ("The Lord of the Rings: Gollum", "Lord of Rings Gollum"),
            ("Transference", "The Transference"),
            (
                "Tony Hawk's Pro Skater 3 + 4",
                "Tony Hawk's™ Pro Skater™ 3 + 4 - Cross-Gen Edition",
            ),
        ] {
            assert!(near(a, b), "{a} / {b}");
        }
        for (a, b) in [
            (
                "Call of Duty: Modern Warfare III",
                "Call of Duty Modern Warfare 3",
            ),
            (
                "Call of Duty: Modern Warfare III",
                "Call of Duty Modern Warfare 3 Cross-Gen Bundle",
            ),
            (
                "Call of Duty: Modern Warfare II",
                "Call of Duty Modern Warfare II Cross-Gen Bundle",
            ),
        ] {
            assert!(near(a, b), "{a} / {b}");
        }
        assert!(written_alike("Dark Souls III", "DARK SOULS™ III"));
        assert!(!written_alike("Dark Souls III", "Dark Souls 3"));
        assert!(!near("Forza Horizon 5", "Forza Horizon 5 Premium Edition"));
        assert!(near_names("").is_empty());
    }
}
