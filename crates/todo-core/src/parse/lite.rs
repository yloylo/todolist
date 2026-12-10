//! The rule-based "lite" parser. No model, no memory cost, runs in microseconds.
//!
//! It understands:
//! - lists: "buy oat milk and eggs" -> "Buy oat milk", "Buy eggs"
//! - dates: today, tonight, tomorrow, weekdays, "next friday", "next week",
//!   "this weekend", "in 3 days"
//! - times: 3pm, 3:30pm, 15:00, "at 4", noon, midnight
//! - priority: "urgent", "asap", "important", "!"
//! - completion: "done with X", "finished X", "did X"; starting: "started X"

use chrono::{Datelike, Duration, NaiveDate, NaiveDateTime, NaiveTime, Timelike, Weekday};

use super::{Intent, MessageParser, NoteDraft, ParseOutput, TaskDraft};
use crate::task::{Due, Priority};

#[derive(Debug, Clone, Default)]
pub struct LiteParser;

const VERBS: &[&str] = &[
    "buy", "get", "call", "email", "text", "message", "pick", "clean", "fix", "book", "pay", "order", "send", "write",
    "read", "wash", "cook", "make", "finish", "start", "check", "renew", "return", "submit", "visit", "water", "walk",
    "feed", "schedule", "cancel", "print", "post", "ship", "file", "update", "review", "plan", "prepare", "bring",
    "grab", "find", "ask", "tell", "reply", "learn", "practice", "study", "go", "take", "drop", "sell", "charge",
    "install", "test", "refill", "collect", "sign", "apply",
];

const FILLER_PREFIXES: &[&str] = &[
    "i need to", "i have to", "i should", "i must", "i gotta", "i want to", "need to", "have to", "remind me to",
    "remember to", "dont forget to", "don't forget to", "do not forget to", "please", "pls", "todo:", "todo", "gotta",
    "should", "add", "new task:", "task:",
];

const SMALL_TALK: &[&str] = &[
    "hi", "hello", "hey", "thanks", "thank you", "thx", "ok", "okay", "cool", "nice", "lol", "yes", "no", "yep", "nope",
    "good morning", "good night",
];

const URGENT: &[&str] = &["urgent", "urgently", "asap", "important", "critical", "immediately"];
const URGENT_LEAD: &[&str] = &["its", "it's", "it", "is", "very", "super", "really", "this", "so"];
const DATE_LEAD: &[&str] = &["by", "on", "at", "until", "before", "due", "for", "this", "around", "@"];

/// Starts that make a message a note.
const NOTE_PREFIX: &[&str] = &[
    "note to self:", "note to self", "note:", "notes:", "note -", "idea:", "thought:", "journal:", "diary:", "fyi:", "fyi",
    "remember that", "for later:", "📝", "💡",
];
/// Starts that make a message a task, even if it reads like a note.
const TASK_PREFIX: &[&str] = &["todo:", "to do:", "to-do:", "task:", "remind me to", "☐", "[ ]"];
/// First words that read like an order to yourself (so a task).
const ACTION_VERBS: &[&str] = &[
    "buy", "get", "call", "text", "email", "mail", "fix", "clean", "wash", "book", "pay", "send", "write", "pick", "check",
    "finish", "do", "go", "take", "read", "order", "cancel", "schedule", "plan", "water", "make", "cook", "bring", "return",
    "renew", "submit", "ask", "tell", "reply", "print", "sign", "pack", "move", "sell", "start", "try", "learn", "install",
    "update", "review", "prepare", "visit", "meet", "walk", "feed", "charge", "post", "upload", "need", "remember",
];

/// Decides if a whole message is a note rather than to-dos.
/// Returns the note text (without a "note:" start) when it is.
pub fn note_text(text: &str) -> Option<String> {
    let t = text.trim();
    let lower = t.to_lowercase();
    if TASK_PREFIX.iter().any(|p| lower.starts_with(p)) {
        return None;
    }
    for p in NOTE_PREFIX {
        if let Some(rest) = lower.strip_prefix(p) {
            if rest.is_empty() || rest.starts_with([' ', ':', '-']) || p.ends_with(':') || !p.is_ascii() {
                let rest = t[t.len() - rest.len()..].trim_start_matches([' ', ':', '-']).trim();
                return (!rest.is_empty()).then(|| rest.to_string());
            }
        }
    }
    // A link on its own: keep it.
    if (lower.starts_with("http://") || lower.starts_with("https://")) && !t.contains(char::is_whitespace) {
        return Some(t.to_string());
    }
    let first = lower.split_whitespace().next().unwrap_or("").trim_matches(|c: char| !c.is_alphanumeric());
    if ACTION_VERBS.contains(&first) {
        return None;
    }
    let words = t.split_whitespace().count();
    // A fact: "the wifi password is hunter2", "Sam's size is M".
    let status = ["done", "finished", "complete", "completed", "started", "urgent", "due"]
        .iter()
        .any(|w| lower.trim_end_matches(['.', '!']).ends_with(w) || lower.contains(&format!(" is {w} ")));
    let fact = !status && [" is ", " are ", " was ", " were ", " = "].iter().any(|w| lower.contains(w)) && t.lines().count() == 1;
    // A long thought: several sentences or many lines.
    let sentences = t.matches(['.', '!']).count();
    let lines = t.lines().filter(|l| !l.trim().is_empty()).count();
    let long = words >= 25 || (words >= 12 && sentences >= 2) || (lines >= 4 && words >= 20);
    if (fact && !t.ends_with('?')) || long {
        return Some(t.to_string());
    }
    None
}

impl MessageParser for LiteParser {
    fn parse(&self, text: &str, now: NaiveDateTime) -> ParseOutput {
        let mut out = ParseOutput::default();
        if let Some(note) = note_text(text) {
            out.intents.push(Intent::Note(NoteDraft::from_text(&note)));
            return out;
        }
        let text = TASK_PREFIX.iter().fold(text.trim().to_string(), |t, p| match t.to_lowercase().strip_prefix(p) {
            Some(rest) if *p != "remind me to" => t[t.len() - rest.len()..].trim().to_string(),
            _ => t,
        });
        for line in text.lines() {
            let line = line.trim().trim_start_matches(['-', '*', '•']).trim();
            if line.is_empty() {
                continue;
            }
            out.intents.extend(parse_line(line, now));
        }
        out
    }
}

#[derive(Debug, Clone)]
struct Tok {
    raw: String,
    norm: String,
    used: bool,
    /// A comma or semicolon followed this word.
    sep_after: bool,
}

fn tokenize(s: &str) -> Vec<Tok> {
    s.split_whitespace()
        .map(|w| {
            let sep_after = w.ends_with(',') || w.ends_with(';');
            let raw = w.trim_end_matches([',', ';']).to_string();
            let norm = raw.to_lowercase().trim_matches(|c: char| ".!?,;:\"()".contains(c)).to_string();
            Tok { raw, norm, used: false, sep_after }
        })
        .collect()
}

fn parse_line(line: &str, now: NaiveDateTime) -> Vec<Intent> {
    let lower = line.to_lowercase();
    let bare = lower.trim_matches(|c: char| !c.is_alphanumeric() && c != ' ' && c != '\'');
    if SMALL_TALK.contains(&bare) || line.trim_end().ends_with('?') {
        return Vec::new();
    }

    // Completion / start: "done with the tax form", "finished X", "started X".
    for (prefixes, done) in [
        (&["done with", "finished with", "i finished", "just finished", "finished", "completed", "i did", "did", "done:", "done"][..], true),
        (&["started on", "started", "starting", "working on", "i'm on", "im on"][..], false),
    ] {
        for p in prefixes {
            if let Some(rest) = lower.strip_prefix(p) {
                if !rest.is_empty() && !rest.starts_with(' ') && !p.ends_with(':') {
                    continue;
                }
                let rest = rest.trim().trim_end_matches(['.', '!']);
                if rest.is_empty() {
                    continue;
                }
                return split_items(rest)
                    .into_iter()
                    .map(|q| if done { Intent::Complete { query: q } } else { Intent::Start { query: q } })
                    .collect();
            }
        }
    }
    // "X is done", "X done"
    for suffix in [" is done", " are done", " done", " is finished", " finished"] {
        if let Some(rest) = lower.trim_end_matches(['.', '!']).strip_suffix(suffix) {
            if !rest.trim().is_empty() && rest.split_whitespace().count() <= 6 {
                return split_items(rest.trim()).into_iter().map(|q| Intent::Complete { query: q }).collect();
            }
        }
    }

    let mut toks = tokenize(line);
    let high = mark_priority(&mut toks) || line.contains('!');
    let due = mark_due(&mut toks, now);
    strip_filler(&mut toks);

    // Rebuild the remaining text, keeping commas as item separators.
    let mut rest = String::new();
    for t in toks.iter() {
        if !t.used {
            if !rest.is_empty() {
                rest.push(' ');
            }
            rest.push_str(&t.raw);
        }
        if t.sep_after && !rest.ends_with(',') && !rest.is_empty() {
            rest.push(',');
        }
    }
    let items = list_items(&rest);
    if items.is_empty() {
        return Vec::new();
    }

    // Carry the verb of the first item: "buy oat milk and eggs" -> "buy eggs".
    let first_verb = items[0].split_whitespace().next().map(str::to_lowercase).filter(|v| VERBS.contains(&v.as_str()));
    let priority = if high {
        Priority::High
    } else if due.is_some() {
        Priority::Medium
    } else {
        Priority::Low
    };

    items
        .into_iter()
        .enumerate()
        .map(|(i, item)| {
            let starts_with_verb = item.split_whitespace().next().is_some_and(|w| VERBS.contains(&w.to_lowercase().as_str()));
            let title = match (&first_verb, i > 0 && !starts_with_verb) {
                (Some(v), true) => format!("{v} {item}"),
                _ => item,
            };
            let title = capitalize(&title);
            let tags = categorize(&title).map(|t| vec![t.to_string()]).unwrap_or_default();
            Intent::Add(TaskDraft { title, priority, due, tags })
        })
        .collect()
}

/// Like [`split_items`], but only for a real list of short things:
/// "oat milk and eggs, bread" is 3 tasks. A long sentence with a comma or
/// "and" in it ("call the landlord and ask about the broken heater") stays
/// one task. Put each task on its own line to split long ones.
fn list_items(s: &str) -> Vec<String> {
    let parts = split_items(s);
    let short = |p: &String| p.split_whitespace().count() <= MAX_LIST_ITEM_WORDS;
    if parts.len() <= 1 || parts.iter().all(short) {
        return parts;
    }
    let whole = clean_item(s);
    if whole.is_empty() { Vec::new() } else { vec![whole] }
}

/// The longest item (in words) that still counts as part of a list.
const MAX_LIST_ITEM_WORDS: usize = 4;

fn clean_item(p: &str) -> String {
    let p = p.trim().trim_matches(|c: char| ".!,;:-".contains(c)).trim().to_string();
    let p = p.strip_prefix("the ").map(str::to_string).unwrap_or(p);
    p.strip_prefix("then ").map(str::to_string).unwrap_or(p)
}

/// Splits "oat milk and eggs, bread" into items, dropping empty and filler parts.
fn split_items(s: &str) -> Vec<String> {
    let mut parts = vec![s.to_string()];
    for sep in [",", ";", " & ", " and ", " + "] {
        parts = parts.iter().flat_map(|p| p.split(sep).map(str::to_string).collect::<Vec<_>>()).collect();
    }
    parts
        .into_iter()
        .map(|p| clean_item(&p))
        .filter(|p| !p.is_empty() && !URGENT_LEAD.contains(&p.to_lowercase().as_str()))
        .collect()
}

fn mark_priority(toks: &mut [Tok]) -> bool {
    let mut high = false;
    for i in 0..toks.len() {
        if URGENT.contains(&toks[i].norm.as_str()) {
            high = true;
            toks[i].used = true;
            let mut j = i;
            while j > 0 && URGENT_LEAD.contains(&toks[j - 1].norm.as_str()) {
                toks[j - 1].used = true;
                // Move a separator ("dentist, its urgent") onto the word before.
                if toks[j - 1].sep_after {
                    toks[j - 1].sep_after = false;
                }
                j -= 1;
            }
            if j > 0 && toks[j - 1].sep_after {
                toks[j - 1].sep_after = false;
            }
        }
    }
    high
}

fn weekday(s: &str) -> Option<Weekday> {
    Some(match s {
        "mon" | "monday" => Weekday::Mon,
        "tue" | "tues" | "tuesday" => Weekday::Tue,
        "wed" | "weds" | "wednesday" => Weekday::Wed,
        "thu" | "thur" | "thurs" | "thursday" => Weekday::Thu,
        "fri" | "friday" => Weekday::Fri,
        "sat" | "saturday" => Weekday::Sat,
        "sun" | "sunday" => Weekday::Sun,
        _ => return None,
    })
}

/// The next date that falls on `wd`; today counts when `allow_today`.
fn next_weekday(from: NaiveDate, wd: Weekday, allow_today: bool) -> NaiveDate {
    let mut d = if allow_today { from } else { from + Duration::days(1) };
    while d.weekday() != wd {
        d += Duration::days(1);
    }
    d
}

fn number_word(s: &str) -> Option<i64> {
    s.parse().ok().or(match s {
        "a" | "an" | "one" => Some(1),
        "two" => Some(2),
        "three" => Some(3),
        "four" => Some(4),
        "five" => Some(5),
        "six" => Some(6),
        "seven" => Some(7),
        _ => None,
    })
}

/// Parses "3pm", "3:30pm", "15:00", "3", with an optional following "pm" token.
fn parse_time(word: &str, next: Option<&str>) -> Option<(NaiveTime, bool)> {
    match word {
        "noon" | "midday" => return Some((NaiveTime::from_hms_opt(12, 0, 0)?, false)),
        "midnight" => return Some((NaiveTime::from_hms_opt(23, 59, 0)?, false)),
        _ => {}
    }
    let (body, mut ampm) = if let Some(b) = word.strip_suffix("am") {
        (b, Some(false))
    } else if let Some(b) = word.strip_suffix("pm") {
        (b, Some(true))
    } else {
        (word, None)
    };
    let mut consumed_next = false;
    if ampm.is_none() {
        match next {
            Some("pm" | "p.m.") => {
                ampm = Some(true);
                consumed_next = true;
            }
            Some("am" | "a.m.") => {
                ampm = Some(false);
                consumed_next = true;
            }
            _ => {}
        }
    }
    let (h, m) = match body.split_once(':') {
        Some((h, m)) => (h.parse::<u32>().ok()?, m.parse::<u32>().ok()?),
        None => (body.parse::<u32>().ok()?, 0),
    };
    if body.is_empty() || m > 59 {
        return None;
    }
    let h = match ampm {
        Some(true) if h < 12 => h + 12,
        Some(false) if h == 12 => 0,
        Some(_) if h > 12 => return None,
        _ => h,
    };
    if h > 23 {
        return None;
    }
    Some((NaiveTime::from_hms_opt(h, m, 0)?, consumed_next))
}

fn mark_due(toks: &mut [Tok], now: NaiveDateTime) -> Option<Due> {
    let today = now.date();
    let mut date: Option<NaiveDate> = None;
    let mut time: Option<NaiveTime> = None;
    let n = toks.len();
    let mut i = 0;
    while i < n {
        let w = toks[i].norm.clone();
        let next = toks.get(i + 1).map(|t| t.norm.clone());
        let mut hit: Vec<usize> = Vec::new();

        match w.as_str() {
            "today" | "tonight" | "tonite" => {
                date = Some(today);
                if w != "today" && time.is_none() {
                    time = NaiveTime::from_hms_opt(19, 0, 0);
                }
                hit.push(i);
            }
            "tomorrow" | "tmrw" | "tmr" | "tomorow" | "tommorow" | "2moro" => {
                date = Some(today + Duration::days(1));
                hit.push(i);
            }
            "weekend" => {
                date = Some(next_weekday(today, Weekday::Sat, true));
                hit.push(i);
            }
            "next" => match next.as_deref() {
                Some("week") => {
                    date = Some(next_weekday(today, Weekday::Mon, false));
                    hit.extend([i, i + 1]);
                }
                Some("weekend") => {
                    date = Some(next_weekday(today, Weekday::Sat, false) + Duration::days(7));
                    hit.extend([i, i + 1]);
                }
                Some(x) if weekday(x).is_some() => {
                    let d = next_weekday(today, weekday(x).unwrap(), false);
                    // "next friday" on a Monday usually means the Friday after this one.
                    date = Some(if (d - today).num_days() < 7 && today.weekday().num_days_from_monday() < d.weekday().num_days_from_monday() { d + Duration::days(7) } else { d });
                    hit.extend([i, i + 1]);
                }
                _ => {}
            },
            "in" => {
                if let (Some(num), Some(unit)) = (next.as_deref().and_then(number_word), toks.get(i + 2).map(|t| t.norm.as_str())) {
                    let days = match unit {
                        "day" | "days" => Some(num),
                        "week" | "weeks" => Some(num * 7),
                        _ => None,
                    };
                    if let Some(days) = days {
                        date = Some(today + Duration::days(days));
                        hit.extend([i, i + 1, i + 2]);
                    }
                }
            }
            _ => {
                if let Some(wd) = weekday(&w) {
                    date = Some(next_weekday(today, wd, true));
                    hit.push(i);
                } else {
                    let after_at = i > 0 && toks[i - 1].norm == "at";
                    let looks_like_time = w.ends_with("am") || w.ends_with("pm") || w.contains(':') || after_at
                        || matches!(next.as_deref(), Some("pm" | "am" | "p.m." | "a.m."))
                        || w == "noon" || w == "midnight" || w == "midday";
                    if looks_like_time {
                        if let Some((mut t, used_next)) = parse_time(&w, next.as_deref()) {
                            // "at 4" means 4pm in a to-do list.
                            if after_at && !w.contains(':') && !used_next && !w.ends_with("am") && !w.ends_with("pm") && (1..=7).contains(&t.hour()) {
                                t = NaiveTime::from_hms_opt(t.hour() + 12, t.minute(), 0).unwrap_or(t);
                            }
                            time = Some(t);
                            hit.push(i);
                            if used_next {
                                hit.push(i + 1);
                            }
                        }
                    }
                }
            }
        }

        if !hit.is_empty() {
            for &h in &hit {
                toks[h].used = true;
            }
            // Drop connector words just before: "by sunday", "on friday at 3pm".
            let mut j = hit[0];
            while j > 0 && DATE_LEAD.contains(&toks[j - 1].norm.as_str()) {
                toks[j - 1].used = true;
                j -= 1;
            }
            i = *hit.iter().max().unwrap() + 1;
        } else {
            i += 1;
        }
    }

    match (date, time) {
        (Some(d), t) => Some(Due { date: d, time: t }),
        // A time with no date: today, or tomorrow if that time has passed.
        (None, Some(t)) => Some(Due { date: if t > now.time() { today } else { today + Duration::days(1) }, time: Some(t) }),
        (None, None) => None,
    }
}

fn strip_filler(toks: &mut [Tok]) {
    let words: Vec<(usize, String)> = toks.iter().enumerate().filter(|(_, t)| !t.used).map(|(i, t)| (i, t.norm.clone())).collect();
    let joined: Vec<&str> = words.iter().map(|(_, w)| w.as_str()).collect();
    let mut best = 0;
    for f in FILLER_PREFIXES {
        let fw: Vec<&str> = f.split_whitespace().collect();
        if joined.len() > fw.len() && joined[..fw.len()] == fw[..] && fw.len() > best {
            best = fw.len();
        }
    }
    for (i, _) in words.iter().take(best) {
        toks[*i].used = true;
    }
}

fn capitalize(s: &str) -> String {
    let s = s.trim();
    let mut c = s.chars();
    match c.next() {
        Some(f) => f.to_uppercase().collect::<String>() + c.as_str(),
        None => String::new(),
    }
}

/// A simple category from keywords. The AI model can do better.
pub fn categorize(title: &str) -> Option<&'static str> {
    let w: Vec<String> = title.to_lowercase().split(|c: char| !c.is_alphanumeric()).map(str::to_string).collect();
    let has = |list: &[&str]| w.iter().any(|x| list.contains(&x.as_str()));
    if has(&["tax", "taxes", "bill", "bills", "invoice", "bank", "rent", "pay", "insurance", "budget"]) {
        Some("finance")
    } else if has(&["flight", "flights", "hotel", "trip", "passport", "visa", "train", "airbnb"]) {
        Some("travel")
    } else if has(&["dentist", "doctor", "gym", "pharmacy", "meds", "medicine", "therapy", "workout"]) {
        Some("health")
    } else if has(&["meeting", "brief", "report", "deck", "client", "deadline", "proposal", "slides", "standup"]) {
        Some("work")
    } else if has(&["buy", "groceries", "milk", "eggs", "bread", "pick", "grab", "store", "shop"]) {
        Some("errands")
    } else if has(&["fix", "clean", "laundry", "wash", "vacuum", "dishes", "trash", "repair", "lamp", "plants"]) {
        Some("home")
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::NaiveDate;

    /// Wednesday 2026-12-09, 10:00.
    fn now() -> NaiveDateTime {
        NaiveDate::from_ymd_opt(2026, 12, 9).unwrap().and_hms_opt(10, 0, 0).unwrap()
    }
    fn d(m: u32, day: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(2026, m, day).unwrap()
    }
    fn t(h: u32, m: u32) -> Option<NaiveTime> {
        NaiveTime::from_hms_opt(h, m, 0)
    }
    fn adds(text: &str) -> Vec<TaskDraft> {
        LiteParser
            .parse(text, now())
            .intents
            .into_iter()
            .map(|i| match i {
                Intent::Add(d) => d,
                other => panic!("expected add, got {other:?}"),
            })
            .collect()
    }

    #[test]
    fn list_with_shared_verb_and_date() {
        let v = adds("buy oat milk and eggs tomorrow");
        assert_eq!(v.len(), 2);
        assert_eq!(v[0].title, "Buy oat milk");
        assert_eq!(v[1].title, "Buy eggs");
        assert_eq!(v[1].due, Some(Due { date: d(12, 10), time: None }));
        assert_eq!(v[0].priority, Priority::Medium);
        assert_eq!(v[0].tags, vec!["errands"]);
    }

    #[test]
    fn long_sentence_stays_one_task() {
        let v = adds("call the landlord and ask him about the broken heater in the kitchen");
        assert_eq!(v.len(), 1, "{v:?}");
        assert_eq!(v[0].title, "Call the landlord and ask him about the broken heater in the kitchen");
        let v = adds("pick up the trailer from the shop, check the tires and lights before the trip");
        assert_eq!(v.len(), 1, "{v:?}");
        // Short lists still split, and so do separate lines.
        assert_eq!(adds("bread, butter and jam").len(), 3);
        assert_eq!(adds("call the landlord about the heater\nbook flights to denver for march").len(), 2);
    }

    #[test]
    fn urgent_weekday_and_time() {
        let v = adds("call dentist friday 3pm, its urgent");
        assert_eq!(v.len(), 1, "{v:?}");
        assert_eq!(v[0].title, "Call dentist");
        assert_eq!(v[0].priority, Priority::High);
        assert_eq!(v[0].due, Some(Due { date: d(12, 11), time: t(15, 0) }));
    }

    #[test]
    fn by_weekday_and_filler() {
        let v = adds("i need to fix this lamp by sunday");
        assert_eq!(v[0].title, "Fix this lamp");
        assert_eq!(v[0].due.unwrap().date, d(12, 13));
        assert_eq!(v[0].tags, vec!["home"]);
    }

    #[test]
    fn times() {
        assert_eq!(adds("standup at 11:30am")[0].due, Some(Due { date: d(12, 9), time: t(11, 30) }));
        assert_eq!(adds("gym at 4")[0].due.unwrap().time, t(16, 0));
        assert_eq!(adds("call mom tonight")[0].due, Some(Due { date: d(12, 9), time: t(19, 0) }));
        assert_eq!(adds("pay rent at 9am")[0].due.unwrap().date, d(12, 10), "9am already passed today");
        assert_eq!(adds("lunch with sam at noon")[0].due.unwrap().time, t(12, 0));
        assert_eq!(adds("call bank 3 pm")[0].due.unwrap().time, t(15, 0));
    }

    #[test]
    fn relative_dates() {
        assert_eq!(adds("renew passport next week")[0].due.unwrap().date, d(12, 14));
        assert_eq!(adds("water plants in 3 days")[0].due.unwrap().date, d(12, 12));
        assert_eq!(adds("clean garage this weekend")[0].due.unwrap().date, d(12, 12));
        assert_eq!(adds("submit report wednesday")[0].due.unwrap().date, d(12, 9), "today counts");
        assert_eq!(adds("submit report next wednesday")[0].due.unwrap().date, d(12, 16));
    }

    #[test]
    fn plain_task_is_low() {
        let v = adds("Fix bike brakes");
        assert_eq!(v[0].title, "Fix bike brakes");
        assert_eq!(v[0].priority, Priority::Low);
        assert_eq!(v[0].due, None);
    }

    #[test]
    fn bullet_lines() {
        let v = adds("- bread\n- butter\n* coffee beans");
        assert_eq!(v.iter().map(|d| d.title.as_str()).collect::<Vec<_>>(), ["Bread", "Butter", "Coffee beans"]);
    }

    #[test]
    fn completion_and_start() {
        let o = LiteParser.parse("done with the tax form", now());
        assert_eq!(o.intents, vec![Intent::Complete { query: "tax form".into() }]);
        let o = LiteParser.parse("finished eggs and milk", now());
        assert_eq!(o.intents.len(), 2);
        let o = LiteParser.parse("tax form is done", now());
        assert_eq!(o.intents, vec![Intent::Complete { query: "tax form".into() }]);
        let o = LiteParser.parse("started on the project brief", now());
        assert_eq!(o.intents, vec![Intent::Start { query: "project brief".into() }]);
    }

    #[test]
    fn notes_vs_tasks() {
        let p = LiteParser;
        let kinds = |m: &str| p.parse(m, now()).intents.iter().map(|i| matches!(i, Intent::Note(_))).collect::<Vec<_>>();
        assert_eq!(kinds("note: wifi password is hunter2"), [true]);
        assert_eq!(kinds("the parking spot is B12"), [true]);
        assert_eq!(kinds("https://example.com/recipe"), [true]);
        assert_eq!(kinds("idea: a garden on the balcony"), [true]);
        assert_eq!(kinds("buy eggs tomorrow"), [false]);
        assert!(!kinds("fix the bike, the brake is loose").contains(&true));
        assert_eq!(kinds("todo: the car is dirty"), [false]);
        match &p.parse("note: Sam likes blue tulips. Her birthday is in May.", now()).intents[0] {
            Intent::Note(n) => {
                assert_eq!(n.title, "Sam likes blue tulips");
                assert!(n.body.ends_with("in May."));
            }
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn small_talk_and_questions_add_nothing() {
        for s in ["thanks", "ok!", "what's due today?", "  "] {
            assert!(LiteParser.parse(s, now()).intents.is_empty(), "{s}");
        }
    }

    #[test]
    fn words_that_contain_done_are_not_completions() {
        let v = adds("donate old clothes");
        assert_eq!(v[0].title, "Donate old clothes");
    }
}
