//! How task titles should look: emojis, tidy titles and the user's own
//! instructions. The AI model gets these as prompt rules; [`apply_style`] is
//! the rule-based version, so the lite parser follows them too.

use serde::{Deserialize, Serialize};

use super::{Intent, ParseOutput};

/// Title style options, set in Settings › AI.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Style {
    /// Start each title with a fitting emoji.
    pub emojis: bool,
    /// Short, clear titles: no "I need to", no trailing punctuation.
    pub tidy: bool,
    /// Free-text rules for the AI model, like "use German" or "keep brand names".
    pub custom: String,
}

impl Default for Style {
    fn default() -> Self {
        Style { emojis: false, tidy: true, custom: String::new() }
    }
}

impl Style {
    /// The custom text, made safe for one line of a prompt.
    pub fn custom_line(&self) -> Option<String> {
        let line: String = self.custom.split_whitespace().collect::<Vec<_>>().join(" ");
        let line: String = line.chars().take(300).collect();
        (!line.is_empty()).then_some(line)
    }
}

/// Keyword → emoji. The first match wins, so specific words come first.
const EMOJIS: &[(&[&str], &str)] = &[
    (&["dentist", "tooth", "teeth"], "🦷"),
    (&["doctor", "pharmacy", "medicine", "pills", "vet"], "🩺"),
    (&["gym", "workout", "run", "yoga", "exercise"], "🏃"),
    (&["birthday", "gift", "present", "party"], "🎁"),
    (&["milk", "eggs", "bread", "groceries", "grocery", "food", "fruit", "coffee"], "🛒"),
    (&["cook", "dinner", "lunch", "breakfast", "recipe", "bake"], "🍳"),
    (&["call", "phone", "ring"], "📞"),
    (&["email", "mail", "reply", "inbox"], "📧"),
    (&["meeting", "standup", "sync", "interview"], "👥"),
    (&["write", "brief", "report", "draft", "essay", "doc"], "📝"),
    (&["read", "book", "study", "learn"], "📚"),
    (&["pay", "bill", "tax", "invoice", "bank", "rent", "budget"], "💸"),
    (&["fix", "repair", "bike", "car", "brake", "brakes"], "🔧"),
    (&["clean", "laundry", "dishes", "vacuum", "tidy", "trash"], "🧹"),
    (&["plant", "plants", "garden", "water"], "🪴"),
    (&["dog", "cat", "pet", "walk"], "🐾"),
    (&["flight", "trip", "travel", "pack", "hotel", "ticket"], "✈️"),
    (&["code", "deploy", "bug", "release", "app", "pr"], "💻"),
    (&["buy", "order", "shop", "pick"], "🛍️"),
    (&["book", "appointment", "schedule", "reserve"], "📅"),
];

fn starts_with_emoji(s: &str) -> bool {
    s.chars().next().is_some_and(|c| {
        let n = c as u32;
        (0x2190..=0x2BFF).contains(&n) || (0x1F000..=0x1FAFF).contains(&n)
    })
}

/// The emoji that fits a title, or a pin when nothing fits.
pub fn emoji_for(title: &str) -> &'static str {
    let words: Vec<String> = title
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(str::to_lowercase)
        .collect();
    for (keys, emoji) in EMOJIS {
        if words.iter().any(|w| keys.contains(&w.as_str()) || keys.contains(&w.trim_end_matches('s'))) {
            return emoji;
        }
    }
    "📌"
}

const FILLERS: &[&str] = &[
    "i need to ", "i have to ", "i should ", "i must ", "i want to ", "i gotta ", "need to ", "have to ",
    "remember to ", "remind me to ", "don't forget to ", "dont forget to ", "gotta ", "please ", "pls ", "maybe ",
];

/// Makes a title short and clean: drops filler like "I need to", extra
/// spaces and trailing punctuation, then starts it with a capital letter.
pub fn tidy_title(title: &str) -> String {
    let mut t: String = title.split_whitespace().collect::<Vec<_>>().join(" ");
    loop {
        let lower = t.to_lowercase();
        match FILLERS.iter().find(|f| lower.starts_with(*f) && t.len() > f.len()) {
            Some(f) => t = t[f.len()..].to_string(),
            None => break,
        }
    }
    t = t.trim_end_matches(['.', ',', ';', ':', '!', '?', ' ']).to_string();
    for tail in [" please", " pls", " asap"] {
        if t.to_lowercase().ends_with(tail) && t.len() > tail.len() {
            t.truncate(t.len() - tail.len());
        }
    }
    let t = t.trim_end_matches(['.', ',', ';', ':', '!', '?', ' ']);
    let mut c = t.chars();
    match c.next() {
        Some(f) => f.to_uppercase().collect::<String>() + c.as_str(),
        None => title.trim().to_string(),
    }
}

/// Applies the style to every new task in a parse result.
pub fn apply_style(out: &mut ParseOutput, style: &Style) {
    for intent in &mut out.intents {
        if let Intent::Add(d) = intent {
            if style.tidy {
                d.title = tidy_title(&d.title);
            }
            if style.emojis && !starts_with_emoji(&d.title) {
                d.title = format!("{} {}", emoji_for(&d.title), d.title);
            } else if !style.emojis && starts_with_emoji(&d.title) {
                // The model added one anyway: take it off.
                let rest = d.title.trim_start_matches(|c: char| !c.is_alphanumeric()).to_string();
                if !rest.is_empty() {
                    d.title = rest;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parse::TaskDraft;
    use crate::task::Priority;

    fn add(title: &str) -> ParseOutput {
        ParseOutput {
            intents: vec![Intent::Add(TaskDraft { title: title.into(), priority: Priority::Low, due: None, tags: vec![] })],
        }
    }
    fn title(out: &ParseOutput) -> &str {
        match &out.intents[0] {
            Intent::Add(d) => &d.title,
            _ => unreachable!(),
        }
    }

    #[test]
    fn tidies_titles() {
        assert_eq!(tidy_title("i need to  call mom please!!"), "Call mom");
        assert_eq!(tidy_title("Remember to pay rent."), "Pay rent");
        assert_eq!(tidy_title("please"), "Please");
    }

    #[test]
    fn adds_and_removes_emojis() {
        let mut out = add("Call dentist");
        apply_style(&mut out, &Style { emojis: true, ..Style::default() });
        assert_eq!(title(&out), "🦷 Call dentist");
        apply_style(&mut out, &Style { emojis: true, ..Style::default() });
        assert_eq!(title(&out), "🦷 Call dentist", "no second emoji");
        apply_style(&mut out, &Style::default());
        assert_eq!(title(&out), "Call dentist");
        assert_eq!(emoji_for("Buy eggs"), "🛒");
        assert_eq!(emoji_for("Ponder life"), "📌");
    }

    #[test]
    fn custom_line_is_one_short_line() {
        let s = Style { custom: "  use\nGerman  ".into(), ..Style::default() };
        assert_eq!(s.custom_line().as_deref(), Some("use German"));
        assert_eq!(Style::default().custom_line(), None);
    }
}
