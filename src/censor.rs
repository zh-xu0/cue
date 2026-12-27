//! Puts stars into swear words, and into words of one's own choice: "f**k". The
//! project keeps the real words. Only what is shown and exported has stars, so
//! that they are gone again when this is switched off.
use crate::timing::spaceless;
use serde::{Deserialize, Serialize};
use std::borrow::Cow;
use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::ops::Range;
use std::sync::{Arc, LazyLock};
use unicode_segmentation::UnicodeSegmentation;

/// Which words get stars. Each level also has those of the ones before.
#[derive(Clone, Copy, Debug, Default, PartialEq, PartialOrd, Serialize, Deserialize)]
pub enum Level {
    #[default]
    Off,
    /// Only words of one's own.
    Own,
    /// The worst swear words too.
    Low,
    Medium,
    /// Also a level from a newer CUE that this one does not know.
    #[serde(other)]
    High,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Censor {
    pub level: Level,
    /// Words of one's own, with commas between them. They stay here while it is
    /// off, for the next time.
    pub words: String,
    /// Swear words of CUE's list that are fine in this video, with all their
    /// forms: "shit" is "shitty" too.
    #[serde(skip_serializing_if = "BTreeSet::is_empty")]
    pub allowed: BTreeSet<String>,
}

impl Censor {
    /// Whether there is anything to look for.
    pub fn on(&self) -> bool {
        self.level > Level::Own || self.level == Level::Own && self.words.chars().any(counts)
    }

    pub fn filter(&self) -> Filter {
        let mut own = Words::default();
        if self.on() {
            entries(&self.words).for_each(|e| own.add(e, Level::Own));
        }
        Filter { censor: self.clone(), own }
    }

    /// Allows a word of the list, or hides it again.
    pub fn toggle(&mut self, word: &str) {
        if !self.allowed.remove(word) {
            self.allowed.insert(word.into());
        }
    }
}

/// Letters and digits, and the signs that people write for one, as in "a$$".
fn counts(c: char) -> bool {
    c.is_alphanumeric() || matches!(c, '$' | '@')
}

/// The parts of a list, with whatever people put between them.
fn entries(list: &str) -> impl Iterator<Item = &str> {
    list.split([',', ';', '\n', '，', '、', '،'])
}

/// What people count as one letter, with its accents.
struct Letter<'a> {
    shown: &'a str,
    /// In small letters. Every gap between two words is a space.
    low: Cow<'a, str>,
    /// Belongs to one word with the letters beside it. Gaps and signs do not,
    /// and in Thai or Chinese there is no telling where a word ends.
    word: bool,
}

impl Letter<'_> {
    fn new(shown: &str) -> Letter<'_> {
        let c = shown.chars().next().unwrap_or(' ');
        let low = match c {
            '’' | '‘' | 'ʼ' | '`' | '´' => "'".into(),
            '-' | '‐' | '‑' | '_' => " ".into(),
            _ if c.is_whitespace() => " ".into(),
            'a'..='z' if shown.len() == 1 => shown.into(),
            _ => shown.to_lowercase().into(),
        };
        Letter { shown, low, word: c.is_alphanumeric() && !tight(c) }
    }

    fn counts(&self) -> bool {
        self.shown.starts_with(counts)
    }
}

fn letters(text: &str) -> Vec<Letter<'_>> {
    text.graphemes(true).map(Letter::new).collect()
}

/// Letters of a script without spaces between its words, or one where small
/// words are written onto the end of others, as in Korean.
fn tight(c: char) -> bool {
    spaceless(c) || matches!(c as u32, 0x1100..=0x11FF | 0x3130..=0x318F | 0xAC00..=0xD7A3)
}

/// The usual endings of an English word: how many of its last letters go, and
/// what comes in their place.
fn endings(word: &str) -> Vec<(usize, String)> {
    let w: Vec<char> = word.chars().rev().collect();
    let mut out = vec![(0, String::new())];
    if w.len() < 3 {
        return out;
    }
    let vowel = |i: usize| "aeiou".contains(w[i]);
    let mut add = |gone: usize, ends: &str| out.extend(ends.split(' ').map(|e| (gone, e.to_string())));
    let hisses = ["s", "x", "z", "ch", "sh"].iter().any(|e| word.ends_with(e));
    match w[0] {
        'y' if !vowel(1) => add(1, "ies ied"),
        'o' => add(0, "s es"),
        _ => add(0, if hisses { "es" } else { "s" }),
    }
    // "poopin" needs the sign after it: a "muffin" is not "muffing".
    match w[0] {
        'e' if w[1] == 'e' => add(0, "d ing in'"),
        'e' => add(1, "ed ing in'"),
        last if last.is_ascii_lowercase() => {
            // "cut" becomes "cutting", "poop" becomes "pooping", and with more
            // vowels it may be either.
            let twice = !vowel(0) && vowel(1) && !vowel(2) && !"wxy".contains(last);
            let vowels = (0..w.len()).filter(|i| vowel(*i)).count();
            if twice {
                add(0, &["ed", "ing", "in'"].map(|e| format!("{last}{e}")).join(" "));
            }
            if !twice || vowels > 1 {
                add(0, "ed ing in'");
            }
        }
        _ => {}
    }
    out
}

/// A word to look for, or several that belong together.
struct Word {
    /// Its letters, and whether each gets a star.
    letters: Vec<(String, bool)>,
    /// Whether other letters may stand right before or after it.
    before: bool,
    after: bool,
    level: Level,
    /// The word that it is counted as, with its stars.
    name: Arc<str>,
    /// The word of the list that it is a form of. Empty for one's own.
    main: Arc<str>,
}

impl Word {
    /// If it stands at this letter of the text: where it ends, and which
    /// letters get a star.
    fn at(&self, text: &[Letter], from: usize) -> Option<Hit<'_>> {
        let (mut i, mut k, mut stars) = (from, 0, Vec::new());
        if joined(text, i) && !self.before {
            return None;
        }
        while let Some((letter, _)) = self.letters.get(k) {
            // How often the letter comes here, and how often it should.
            let want = self.letters[k..].iter().take_while(|l| l.0 == *letter).count();
            let mut have = text[i..].iter().take_while(|l| l.low == *letter).count();
            if self.after && k + want == self.letters.len() {
                have = have.min(want);
            }
            // Shouted words are stretched: "fuuuck". No ordinary word has a
            // letter three times, but "god" with one more "o" is good.
            let stretched = have > want && (have > 2 || letter == " ");
            if have != want && !stretched {
                return None;
            }
            stars.extend((0..have).filter(|o| self.letters[k + o.saturating_sub(have - want)].1).map(|o| i + o));
            (i, k) = (i + have, k + want);
        }
        (self.after || !joined(text, i)).then_some(Hit { place: from..i, stars, name: &self.name, main: &self.main })
    }
}

/// Whether the letters before and after this place belong to one word.
fn joined(text: &[Letter], i: usize) -> bool {
    i > 0 && i < text.len() && text[i - 1].word && text[i].word
}

/// Where a word was found, and the letters of it that get a star.
struct Hit<'a> {
    place: Range<usize>,
    stars: Vec<usize>,
    name: &'a str,
    main: &'a str,
}

/// A word that gets stars, as others see it, and how often it is there.
#[derive(Debug, PartialEq)]
pub struct Found {
    pub word: String,
    pub times: usize,
    /// How often in each form, such as "f**king". The most frequent first.
    pub forms: Vec<(String, usize)>,
}

/// How letters begin: the first one, and the next one that is not the same.
type Begin = (Option<char>, Option<char>);

fn begin<'a>(mut letters: impl Iterator<Item = &'a str>) -> Begin {
    let first = letters.next();
    let start = |l: Option<&str>| l.and_then(|l| l.chars().next());
    (start(first), start(letters.find(|l| Some(*l) != first)))
}

/// A word of the list without the marks that it has there.
fn plain(entry: &str) -> String {
    entry.trim().replace(['*', '|'], "")
}

/// Words by how they begin, because somebody may have a list of thousands.
#[derive(Default)]
struct Words {
    all: HashMap<Begin, Vec<Word>>,
    /// Whether some of them are also found within longer words.
    within: bool,
}

impl Words {
    /// Adds words with commas between them. They are counted as the first one.
    fn add(&mut self, list: &str, level: Level) {
        let mut name = None;
        let first = entries(list).next().filter(|_| level > Level::Own);
        let main: Arc<str> = first.map_or(String::new(), plain).into();
        entries(list).for_each(|e| self.add_one(e.trim(), level, &mut name, &main));
    }

    fn add_one(&mut self, entry: &str, level: Level, name: &mut Option<Arc<str>>, main: &Arc<str>) {
        // Only the words that CUE knows have these marks. A "sh**" in one's own
        // list must not hide "she".
        let known = level > Level::Own;
        let (before, after) = (known && entry.starts_with('*'), known && entry.ends_with('*'));
        let skipped = entry.split_once('|').map_or(0, |(head, _)| letters(head).iter().filter(|l| l.counts()).count());
        let entry = entry.replace('|', "");
        let mut all = letters(&entry);
        // Without quotes and other signs around it.
        while all.last().is_some_and(|l| !l.counts()) {
            all.pop();
        }
        let all: Vec<Letter> = all.into_iter().skip_while(|l| !l.counts()).collect();
        let tight = all.iter().any(|l| l.shown.chars().any(tight));
        // One letter is no word, except in Chinese and the like.
        let alone = tight && all.len() == 1;
        // Enough is left of every word to know it: "f**k", "a*s", "s.*.b".
        let mut base: Vec<(String, bool)> = Vec::new();
        for word in all.split_inclusive(|l| matches!(&*l.low, " " | "'")) {
            let n = word.iter().filter(|l| l.counts()).count();
            let from = if base.is_empty() { skipped } else { 0 };
            let mut i = 0;
            for l in word {
                let star = l.counts() && (i == from + 1 || i == from + 2 && n > from + 3 || alone);
                i += usize::from(l.counts());
                base.push((l.low.to_string(), star));
            }
        }
        base.dedup_by(|b, a| a.0 == " " && b.0 == " ");
        if !base.iter().any(|l| l.1) {
            return;
        }
        let name = name.get_or_insert_with(|| base.iter().map(|(l, star)| if *star { "*" } else { l }).collect::<String>().into());
        let last: String = all.rsplit(|l| !l.word).next().unwrap_or(&[]).iter().map(|l| &*l.low).collect();
        let ends = if after || tight { vec![(0, String::new())] } else { endings(&last) };
        for (gone, end) in ends {
            let mut letters = base[..base.len() - gone].to_vec();
            letters.extend(end.chars().map(|c| (c.to_string(), false)));
            let word = Word { letters, before: before || tight, after: after || tight, level, name: name.clone(), main: main.clone() };
            self.within |= word.before;
            self.all.entry(begin(word.letters.iter().map(|l| &*l.0))).or_default().push(word);
        }
    }

    /// The longest of the words that begin at this letter. If there are
    /// several, the first in the list.
    fn at(&self, text: &[Letter], i: usize, level: Level) -> Option<Hit<'_>> {
        if self.all.is_empty() || joined(text, i) && !self.within {
            return None;
        }
        let (first, next) = begin(text[i..].iter().map(|l| &*l.low));
        // Some have only one letter, as often as it may come: "哈哈".
        let some = [next, None].into_iter().filter_map(|n| self.all.get(&(first, n))).flatten();
        some.rev().filter(|w| w.level <= level).filter_map(|w| w.at(text, i)).max_by_key(|h| h.place.end)
    }
}

const LIST: &str = include_str!("../assets/swear-words.txt");

/// The lines of the list with their level. What is `Off` only looks like a
/// swear word.
fn lines() -> Vec<(Level, String)> {
    let (mut out, mut level) = (Vec::new(), Level::Off);
    // A line that begins with a space goes on with the one before.
    for line in LIST.replace("\n ", " ").lines().filter(|l| !l.is_empty() && !l.starts_with('#')) {
        match line {
            "[low]" => level = Level::Low,
            "[medium]" => level = Level::Medium,
            "[high]" => level = Level::High,
            "[fine]" => level = Level::Off,
            words => out.push((level, words.to_string())),
        }
    }
    out
}

/// The words that CUE knows, and those that only look like one of them.
static KNOWN: LazyLock<(Words, Words)> = LazyLock::new(|| {
    let (mut rude, mut fine) = (Words::default(), Words::default());
    for (level, words) in lines() {
        match level {
            Level::Off => fine.add(&words, Level::Own),
            _ => rude.add(&words, level),
        }
    }
    (rude, fine)
});

/// A swear word that CUE knows, for people who want to see them all.
pub struct Known {
    /// The first level that hides it.
    pub level: Level,
    pub word: String,
    /// The same with its stars.
    pub shown: String,
}

/// The first word of each line of the list. The others are forms of it, and
/// nobody needs to read "fuuck" as well.
pub fn known() -> &'static [Known] {
    static ALL: LazyLock<Vec<Known>> = LazyLock::new(|| {
        let filter = Censor { level: Level::High, ..Default::default() }.filter();
        let first = |(level, words): (Level, String)| {
            let word = plain(entries(&words).next()?);
            (level != Level::Off).then(|| Known { level, shown: filter.hide(&word).into(), word })
        };
        lines().into_iter().filter_map(first).collect()
    });
    &ALL
}

/// A censor that is ready to look for its words.
#[derive(Default)]
pub struct Filter {
    /// What it was made from.
    pub censor: Censor,
    own: Words,
}

impl Filter {
    fn hits<'a>(&'a self, text: &[Letter]) -> Vec<Hit<'a>> {
        let (rude, ordinary) = &*KNOWN;
        let (mut out, mut i, mut fine) = (Vec::new(), 0, 0);
        while i < text.len() {
            let next = |words: &'a Words| words.at(text, i, self.censor.level);
            fine = next(ordinary).map_or(0, |h| h.place.end).max(fine);
            // One's own words get stars wherever they are, also in "Moby Dick".
            match next(&self.own).or_else(|| next(rude).filter(|_| i >= fine)) {
                // The longest one decides: "ass" may be fine and "asshole" not.
                Some(h) if self.censor.allowed.contains(h.main) => i = h.place.end,
                Some(h) => {
                    i = h.place.end;
                    out.push(h);
                }
                None => i += 1,
            }
        }
        out
    }

    /// The text as others see it.
    pub fn hide<'a>(&self, text: &'a str) -> Cow<'a, str> {
        if !self.censor.on() {
            return text.into();
        }
        let letters = letters(text);
        let stars: Vec<usize> = self.hits(&letters).into_iter().flat_map(|h| h.stars).collect();
        if stars.is_empty() {
            return text.into();
        }
        letters.iter().enumerate().map(|(i, l)| if stars.binary_search(&i).is_ok() { "*" } else { l.shown }).collect()
    }

    /// Counts the words of these texts that get stars. The most frequent first.
    pub fn found<'a>(&self, texts: impl Iterator<Item = &'a str>) -> Vec<Found> {
        let mut all: BTreeMap<&str, BTreeMap<String, usize>> = BTreeMap::new();
        for text in texts {
            let letters = letters(text);
            let hits = self.hits(&letters);
            let mut done = 0;
            for h in &hits {
                // The whole word, also if only a part of it was looked for.
                let (mut a, mut b) = (h.place.start, h.place.end);
                while joined(&letters, a) {
                    a -= 1;
                }
                while joined(&letters, b) {
                    b += 1;
                }
                if b > done {
                    let star = |i: usize| hits.iter().any(|h| h.stars.contains(&i));
                    let word = (a..b).map(|i| if star(i) { "*" } else { &*letters[i].low }).collect();
                    *all.entry(h.name).or_default().entry(word).or_default() += 1;
                    done = b;
                }
            }
        }
        let count = |(word, forms): (&str, BTreeMap<String, usize>)| {
            let mut forms: Vec<_> = forms.into_iter().collect();
            forms.sort_by_key(|f| Reverse(f.1));
            Found { word: word.into(), times: forms.iter().map(|f| f.1).sum(), forms }
        };
        let mut all: Vec<Found> = all.into_iter().map(count).collect();
        all.sort_by_key(|f| Reverse(f.times));
        all
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(level: Level, words: &str) -> Filter {
        Censor { level, words: words.into(), ..Default::default() }.filter()
    }
    fn is(f: &Filter, all: &[(&str, &str)]) {
        for (real, shown) in all {
            assert_eq!(f.hide(real), *shown);
        }
    }

    #[test]
    fn nothing_is_hidden_at_first() {
        let c = Censor::default();
        assert!(!c.on());
        assert_eq!(c.filter().hide("what the fuck, poop"), "what the fuck, poop");
        // Commas alone are no words.
        assert!(!at(Level::Own, " , *, ").censor.on() && at(Level::Own, ", poop").censor.on());
        // Words are kept while it is off, and nothing is done with them.
        let off = at(Level::Off, "poop");
        assert!(!off.censor.on() && off.found(["poop"].into_iter()).is_empty());
        assert_eq!(off.hide("what the fuck, poop"), "what the fuck, poop");
    }

    #[test]
    fn each_level_adds_to_the_one_before() {
        let text = "fuck this shit, damn";
        for (level, shown) in [
            (Level::Off, text),
            (Level::Own, text),
            (Level::Low, "f**k this shit, damn"),
            (Level::Medium, "f**k this s**t, damn"),
            (Level::High, "f**k this s**t, d**n"),
        ] {
            is(&at(level, ""), &[(text, shown)]);
        }
    }

    #[test]
    fn words_can_still_be_known() {
        is(
            &at(Level::High, ""),
            &[
                ("FUCK! Fucking hell...", "F**K! F**king h**l..."),
                ("fuckin' fucked-up", "f**kin' f**ked-up"),
                ("You MOTHERFUCKER", "You MOTHERF**KER"),
                ("absofuckinglutely", "absof**kinglutely"),
                ("bullshit, bullshitting, shitty", "bulls**t, bulls**tting, s**tty"),
                ("sons of bitches, bitch’s", "sons of b**ches, b**ch’s"),
                ("dumbass, asses, ass", "dumba*s, a*ses, a*s"),
                ("goddamn it, goddammit", "godd**n it, godd**mit"),
                ("pussies, crapped, pissed", "p**sies, c**pped, p**sed"),
            ],
        );
    }

    #[test]
    fn stretched_words_are_found_too() {
        is(
            &at(Level::High, "god, poop"),
            &[
                ("FUUUUCK shiiiit FFFFUCK", "F*****K s*****t FFFF**K"),
                ("fuckkkk asssss", "f**kkkk a****s"),
                ("fuuck", "f**ck"),
                ("pooooop", "p*****p"),
                // Only two of a letter may make another word.
                ("oh my god, that is good", "oh my g*d, that is good"),
                ("Shiite and Sunni, assess", "Shiite and Sunni, assess"),
            ],
        );
    }

    #[test]
    fn ordinary_words_and_names_stay() {
        let text = "Class assassins pass the cocktail, Dickens! Hello, shell. He'll scrap the Scunthorpe shiitake grass. \
                    Hajimemashite, Yoshitaka: arigatou gozaimashita. A peacock and a raccoon assess the document in Saturday's saltwater. \
                    Moby Dick, Dick Van Dyke, a Maine Coon and Hell’s Kitchen. He cocked the gun, spic-and-span.";
        is(&at(Level::High, ""), &[(text, text)]);
    }

    #[test]
    fn words_of_ones_own() {
        let f = at(Level::Own, " poop, Pineapple ;kill\nson of a gun,y'all, up, X");
        assert_eq!(f.hide("poop on a pineapple. What the fuck"), "p**p on a p**eapple. What the fuck");
        is(
            &f,
            &[
                ("Poops, pooping, POOPED", "P**ps, p**ping, P**PED"),
                ("popping, poopy, whoop", "popping, poopy, whoop"),
                ("kills killed killer", "k**ls k**led killer"),
                ("You son of\na gun!", "You s*n o*\na g*n!"),
                ("Y’all come up. Supper", "Y’a*l come u*. Supper"),
                ("x marks it", "x marks it"),
            ],
        );
        // They are found in names as well, which the levels leave alone.
        is(&at(Level::Medium, "dick"), &[("Moby Dick is a dick", "Moby D**k is a d**k")]);
        is(&at(Level::Medium, "moby"), &[("Moby Dick is a dick", "M**y Dick is a d**k")]);
    }

    #[test]
    fn signs_in_words_of_ones_own() {
        // Around a word they do not belong to it. Within it they do.
        is(
            &at(Level::Own, "\"poop\", (crap), s.o.b., a$$, $hit, sh!t"),
            &[("Poop! Crap?", "P**p! C**p?"), ("You S.O.B., you a$$!", "You S.*.B., you a*$!"), ("$hit costs $5, SH!T", "$**t costs $5, S*!T")],
        );
        // Words that have stars already do not hide others, and nor do single
        // letters, which are there while a longer word is typed.
        let text = "She said so. It's a fact, a crappy one";
        is(&at(Level::Own, "s***, sh**, f*, a, *, crap*, a b"), &[(text, text)]);
    }

    #[test]
    fn languages_without_spaces() {
        let f = at(Level::Own, "เหี้ย, 馬鹿, バカ, 바보, ควย, Scheiße, блин");
        is(
            &f,
            &[
                ("ไอ้เหี้ยเอ๊ย", "ไอ้เ*ยเอ๊ย"),
                ("お前は馬鹿だな、バカ!", "お前は馬*だな、バ*!"),
                ("야 바보야", "야 바*야"),
                ("SCHEISSE, Scheiße! Блин...", "SCHEISSE, S**eiße! Б**н..."),
            ],
        );
        // One letter can be a word here.
        is(&at(Level::Own, "操, 哈哈"), &[("我操你", "我*你"), ("哈哈你", "哈*你")]);
        // English words between them are found, and every one is counted.
        is(&at(Level::High, ""), &[("นี่crapเลย", "นี่c**pเลย")]);
        let found = f.found(["お前は馬鹿だな馬鹿", "馬鹿馬鹿"].into_iter());
        assert_eq!(found, [Found { word: "馬*".into(), times: 4, forms: vec![("馬*".into(), 4)] }]);
    }

    #[test]
    fn usual_endings() {
        let all = |w: &str| {
            let one = |(gone, end): (usize, String)| w[..w.len() - gone].to_string() + &end;
            endings(w).into_iter().map(one).collect::<Vec<_>>().join(" ")
        };
        assert_eq!(all("poop"), "poop poops pooped pooping poopin'");
        assert_eq!(all("cut"), "cut cuts cutted cutting cuttin'");
        assert_eq!(all("bake"), "bake bakes baked baking bakin'");
        assert_eq!(all("pee"), "pee pees peed peeing peein'");
        assert_eq!(all("baby"), "baby babies babied babyed babying babyin'");
        assert_eq!(all("fähre"), "fähre fähres fähred fähring fährin'");
        assert_eq!(all("30k"), "30k 30ks 30ked 30king 30kin'");
        assert_eq!(all("bitch"), "bitch bitches bitched bitching bitchin'");
        assert_eq!(all("up"), "up");
        assert!(all("cancel").contains("canceled cancel") && all("cancel").contains("cancelled"));
    }

    #[test]
    fn found_words_are_counted() {
        let f = at(Level::High, "poop, Pineapple");
        let texts = ["Fuck, FUCK the fucking", "fuckfuck the motherfucker", "poop\nno shit", "Poops! Shitty dumbass"];
        let found = f.found(texts.into_iter());
        let say = |f: &Found| (f.word.clone(), f.times, f.forms.iter().map(|(w, n)| format!("{w} {n}")).collect::<Vec<_>>().join(", "));
        let is = |w: &str, n: usize, forms: &str| (w.to_string(), n, forms.to_string());
        assert_eq!(
            found.iter().map(say).collect::<Vec<_>>(),
            [
                is("f**k", 5, "f**k 2, f**kf**k 1, f**king 1, motherf**ker 1"),
                is("p**p", 2, "p**p 1, p**ps 1"),
                is("s**t", 2, "s**t 1, s**tty 1"),
                is("a*s", 1, "dumba*s 1"),
            ]
        );
        assert!(f.found(["none of them"].into_iter()).is_empty());
    }

    /// The list is a file that people may add to.
    #[test]
    fn every_known_word_gets_stars_but_not_many() {
        let mut seen = std::collections::HashSet::new();
        // Every form too, also those that nobody sees in the window.
        let rude = lines().into_iter().filter(|l| l.0 != Level::Off);
        for (level, word) in rude.flat_map(|(level, words)| entries(&words).map(|w| (level, plain(w))).collect::<Vec<_>>()) {
            let shown = at(Level::High, "").hide(&word).into_owned();
            assert!(seen.insert(word.clone()), "{word} is there twice");
            let stars = shown.matches('*').count();
            assert!((1..=2).contains(&stars) && shown.len() == word.len(), "{word}: {shown}");
            assert_eq!(shown.chars().next(), word.chars().next(), "{shown}");
            // It is in the level that hides it first.
            let before = [Level::Low, Level::Medium, Level::High].into_iter().find(|l| at(*l, "").hide(&word) != word);
            assert_eq!(before, Some(level), "{word}");
        }
        assert!(seen.len() > 100 && !seen.contains(&String::new()), "{}", seen.len());
        let fine: Vec<_> = lines().into_iter().filter(|l| l.0 == Level::Off).collect();
        for w in fine.iter().flat_map(|l| entries(&l.1)) {
            assert_eq!(at(Level::High, "").hide(w), w);
        }
        assert!(fine.len() > 5);
    }

    #[test]
    fn words_can_be_allowed_with_their_forms() {
        let mut c = Censor { level: Level::High, ..Default::default() };
        c.toggle("ass");
        is(&c.filter(), &[("Ass, asses, you dumbass", "Ass, asses, you dumbass"), ("oh crap, asshole, arse", "oh c**p, a**hole, a**e")]);
        c.toggle("shit");
        c.toggle("ass");
        assert_eq!(c.allowed, ["shit".to_string()].into());
        is(&c.filter(), &[("shit, bullshit, shits, shitty, shiiit, ass", "shit, bullshit, shits, shitty, shiiit, a*s")]);
        // Not counted either, and one's own words are not affected.
        assert_eq!(c.filter().found(["shitty damn"].into_iter()).len(), 1);
        c.words = "shitty".into();
        assert_ne!(c.filter().hide("shitty"), "shitty");
    }

    #[test]
    fn only_main_words_are_shown_and_all_forms_are_hidden() {
        let shown: Vec<&str> = known().iter().map(|k| &*k.word).collect();
        assert!(shown.contains(&"fuck") && shown.contains(&"ass"));
        for form in ["fuuck", "fukkin", "shitty", "dumbass", "cunty"] {
            assert!(!shown.contains(&form));
            assert!(at(Level::High, "").hide(form).contains('*'), "{form}");
        }
        // Each of them can be allowed, with every form that is in the list.
        for (_, words) in lines().iter().filter(|l| l.0 != Level::Off) {
            let forms: Vec<String> = entries(words).map(plain).collect();
            let one = Censor { level: Level::High, allowed: [forms[0].clone()].into(), ..Default::default() }.filter();
            for form in &forms {
                assert_eq!(one.hide(form), *form);
            }
        }
    }

    #[test]
    fn a_level_from_a_newer_cue_is_the_highest_one() {
        let read = |s: &str| serde_json::from_str::<Censor>(s).unwrap();
        assert_eq!(read(r#"{"level":"Extreme"}"#).level, Level::High);
        assert_eq!(read(r#"{"level":"Low","words":"a"}"#), Censor { level: Level::Low, words: "a".into(), ..Default::default() });
        assert_eq!(read("{}"), Censor::default());
    }
}
