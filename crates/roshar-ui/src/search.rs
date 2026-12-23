//! Search over everything there is to read about, and the towns. Forgiving about spelling, as many
//! readers know these names only from the audio books: "Colinar" finds Kholinar.

use roshar_pack::{LoreKind, WorldPack};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Found {
    /// Index into `WorldPack::lore`.
    Entry(usize),
    /// Index into `WorldPack::settlements`, for towns that no entry tells about.
    Town(usize),
}

struct Item {
    found: Found,
    /// Words of the name and of the text, made simple.
    name: Vec<String>,
    text: Vec<String>,
    /// Between equally good matches: places, then people, groups and events.
    order: u8,
}

pub struct Index(Vec<Item>);

/// Lower case without accents, with the spellings of one sound made the same.
fn simple(word: &str) -> String {
    let mut out = String::new();
    for c in word.chars().flat_map(char::to_lowercase) {
        match c {
            'á' | 'à' | 'â' | 'ä' | 'ã' => out.push('a'),
            'é' | 'è' | 'ê' | 'ë' => out.push('e'),
            'í' | 'ì' | 'î' | 'ï' => out.push('i'),
            'ó' | 'ò' | 'ô' | 'ö' | 'õ' => out.push('o'),
            'ú' | 'ù' | 'û' | 'ü' => out.push('u'),
            c if c.is_alphanumeric() => out.push(c),
            _ => {}
        }
    }
    out
}

/// How a word sounds, roughly: for "Kholinar" and "Colinar", "Jasnah" and "Yasna".
fn sound(word: &str) -> String {
    let mut out = String::new();
    let hard = word
        .replace("kh", "k")
        .replace("ck", "k")
        .replace("ph", "f");
    for c in hard.chars() {
        let c = match c {
            'c' | 'q' => 'k',
            'z' => 's',
            'y' | 'j' => 'i',
            'w' => 'v',
            'h' if !out.is_empty() => continue,
            c => c,
        };
        if !out.ends_with(c) {
            out.push(c);
        }
    }
    out
}

fn words(text: &str) -> Vec<String> {
    // Apostrophes belong to a word: "Dawn's Shadow".
    let separate = |c: char| c.is_whitespace() || matches!(c, '-' | '–' | '—' | '/' | '(' | ')');
    let words = text.split(separate).map(simple);
    words.filter(|w| !w.is_empty()).collect()
}

/// Fewest letters to add, drop, change or swap with a neighbour to get from `a` to the beginning of
/// `b`, or to all of it if `whole`.
fn distance(a: &str, b: &str, whole: bool) -> usize {
    let (a, b): (Vec<char>, Vec<char>) = (a.chars().collect(), b.chars().collect());
    let mut before: Vec<usize> = Vec::new();
    let mut last: Vec<usize> = (0..=b.len()).collect();
    for i in 1..=a.len() {
        let mut row = vec![i];
        for j in 1..=b.len() {
            let same = a[i - 1] == b[j - 1];
            let mut best = (last[j - 1] + usize::from(!same))
                .min(last[j] + 1)
                .min(row[j - 1] + 1);
            if i > 1 && j > 1 && a[i - 1] == b[j - 2] && a[i - 2] == b[j - 1] {
                best = best.min(before[j - 2] + 1);
            }
            row.push(best);
        }
        before = std::mem::replace(&mut last, row);
    }
    if whole {
        last[b.len()]
    } else {
        last.into_iter().min().unwrap_or(0)
    }
}

/// How badly a typed word fits one of a name; `None` if it doesn't.
fn misfit(typed: &str, word: &str) -> Option<u32> {
    if typed == word {
        return Some(0);
    }
    if word.starts_with(typed) {
        return Some(2);
    }
    let letters = typed.chars().count();
    if letters >= 3 && word.contains(typed) {
        return Some(6);
    }
    let allowed = match letters {
        0..=2 => return None,
        3..=4 => 1,
        5..=7 => 2,
        _ => 3,
    };
    let (typed_sound, word_sound) = (sound(typed), sound(word));
    // The first letter is rarely wrong, unless the word sounds the same.
    let alike = typed_sound.chars().next() == word_sound.chars().next();
    let by = |whole| {
        let sounds = distance(&typed_sound, &word_sound, whole);
        sounds.min(distance(typed, word, whole)) + usize::from(!alike)
    };
    let whole = by(true);
    if whole <= allowed {
        return Some(8 + 3 * whole as u32);
    }
    // Still typing: the beginning of a word, with fewer mistakes.
    let begun = by(false);
    (letters >= 4 && begun < allowed).then_some(12 + 4 * begun as u32)
}

impl Index {
    pub fn new(world: &WorldPack) -> Self {
        let mut items: Vec<Item> = (world.lore.entries.iter().enumerate())
            .map(|(i, e)| Item {
                found: Found::Entry(i),
                name: words(&e.name),
                text: words(&e.text),
                order: match e.kind {
                    LoreKind::Place(ref p) => u8::from(p.shadesmar) * 4,
                    LoreKind::Character => 1,
                    LoreKind::Group => 2,
                    LoreKind::Event(_) => 3,
                },
            })
            .collect();
        let told = |i: usize| {
            let mut places = world.lore.entries.iter().filter_map(|e| e.place());
            places.any(|p| p.settlement == Some(i as u16))
        };
        let towns = world.settlements.iter().enumerate();
        items.extend(towns.filter(|(i, _)| !told(*i)).map(|(i, s)| Item {
            found: Found::Town(i),
            name: words(&s.name),
            text: Vec::new(),
            order: 0,
        }));
        Self(items)
    }

    /// The best matches first, at most `most`. Every word of the query must fit somewhere.
    pub fn find(&self, query: &str, most: usize, shown: impl Fn(&Found) -> bool) -> Vec<Found> {
        let typed = words(query);
        if typed.is_empty() {
            return Vec::new();
        }
        let mut found: Vec<(u32, u8, usize, usize)> = Vec::new();
        for (i, item) in self.0.iter().enumerate().filter(|(_, i)| shown(&i.found)) {
            let whole: String = item.name.concat();
            let fit = |t: &String| {
                let first = item.name.first().and_then(|w| misfit(t, w));
                // Not the first word of the name: a little worse.
                let others = item.name.iter().skip(1).filter_map(|w| misfit(t, w)).min();
                let told = t.len() >= 4 && item.text.iter().any(|w| w.starts_with(t.as_str()));
                [first, others.map(|m| m + 1), told.then_some(30)]
                    .into_iter()
                    .flatten()
                    .min()
            };
            let each: Option<u32> = typed.iter().map(fit).sum();
            // "Thaylencity", "Tubayla"
            let joined = misfit(&typed.concat(), &whole).filter(|_| item.name.len() > 1);
            if let Some(score) = each.into_iter().chain(joined).min() {
                found.push((score, item.order, whole.len(), i));
            }
        }
        found.sort_unstable();
        // Loose matches only help when there is nothing better.
        let best = found.first().map_or(0, |f| f.0);
        let good = found.iter().take_while(|f| f.0 <= best + 22);
        good.take(most).map(|f| self.0[f.3].found).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_are_found_however_they_are_spelled() {
        let path = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../world/build/roshar.world"
        );
        let Ok(bytes) = std::fs::read(path) else {
            return;
        };
        let world = roshar_pack::codec::decode_world(&bytes).unwrap();
        let index = Index::new(&world);
        let first = |query: &str| match index.find(query, 8, |_| true).first() {
            Some(&Found::Entry(i)) => world.lore.entries[i].id.clone(),
            Some(&Found::Town(i)) => world.settlements[i].name.clone(),
            None => String::new(),
        };
        for (query, id) in [
            ("Kholinar", "places/kholinar"),
            ("khol", "places/kholinar"),
            ("colinar", "places/kholinar"),
            ("kolinar", "places/kholinar"),
            ("uritheru", "places/urithiru"),
            ("Yurithiru", "places/urithiru"),
            ("carbranth", "places/kharbranth"),
            ("ja keved", "places/jah-keved"),
            ("jahkeved", "places/jah-keved"),
            ("thailen city", "places/thaylen-city"),
            ("city thaylen", "places/thaylen-city"),
            ("dalenar", "characters/dalinar"),
            ("yasna", "characters/jasnah"),
            ("shalan", "characters/shallan"),
            ("caladin", "characters/kaladin"),
            ("zeth", "characters/szeth"),
            ("taravanjan", "characters/taravangian"),
            ("goastbloods", "groups/ghostbloods"),
            ("dawns shadow", "places/dawns-shadow"),
            ("shatered planes", "places/shattered-plains"),
            ("relu", "Relu-na"),
            ("wit", "characters/wit"),
        ] {
            assert_eq!(first(query), id, "{query}");
        }
        assert!(
            index.find("", 8, |_| true).is_empty() && index.find("  -", 8, |_| true).is_empty()
        );
        assert!(index.find("xqzzv", 8, |_| true).is_empty());
        // Words of the text count too: this one is in no name.
        assert!(first("windblades").contains("kholinar"));
        assert!(index.find("a", 8, |_| true).len() <= 8);
    }
}
