//! The prompt for the model and the checks on what it answers.

use chrono::{Datelike, NaiveDate, NaiveDateTime, NaiveTime};
use serde::Deserialize;
use todo_core::{Due, Intent, NoteDraft, ParseOutput, Priority, Style, TaskDraft};

use crate::LlmError;

/// Builds a short few-shot prompt. Small models follow examples better than rules.
pub fn build_prompt(message: &str, now: NaiveDateTime) -> String {
    build_prompt_styled(message, now, &Style::default())
}

/// The style rules as prompt lines. Empty when there is nothing extra.
fn style_rules(style: &Style) -> String {
    let mut rules = String::new();
    if style.tidy {
        rules.push_str("Write each title short and clear: start with a verb, fix spelling, at most 6 words.\n");
    }
    if style.emojis {
        rules.push_str("Start each title with one fitting emoji.\n");
    }
    if let Some(custom) = style.custom_line() {
        rules.push_str(&format!("The user's own rules for titles: {custom}\n"));
    }
    rules
}

/// [`build_prompt`] with the user's title style.
pub fn build_prompt_styled(message: &str, now: NaiveDateTime, style: &Style) -> String {
    let rules = style_rules(style);
    let today = now.format("%Y-%m-%d (%A)");
    let msg = message.replace('\n', " / ");
    format!(
        r#"You turn chat messages into to-do JSON. Today is {today}.
Output only JSON: {{"tasks":[{{"title":str,"priority":"low"|"medium"|"high","due_date":"YYYY-MM-DD"|null,"due_time":"HH:MM"|null,"tags":[str]}}],"done":[str],"started":[str],"notes":[str]}}
Split a message into several tasks only when it lists short separate things. A long sentence is one task, even with "and" or commas in it. Each line can be its own task.
"done" lists tasks the user finished. "started" lists tasks the user began. "notes" keeps facts, ideas, links and thoughts that are not things to do (copy the text). Small talk gives empty lists.
{rules}
Message: buy oat milk and eggs tomorrow
JSON: {{"tasks":[{{"title":"Buy oat milk","priority":"medium","due_date":"{tomorrow}","due_time":null,"tags":["errands"]}},{{"title":"Buy eggs","priority":"medium","due_date":"{tomorrow}","due_time":null,"tags":["errands"]}}],"done":[],"started":[]}}

Message: finally finished the tax form
JSON: {{"tasks":[],"done":["tax form"],"started":[],"notes":[]}}

Message: the wifi password at mom's is sunflower42
JSON: {{"tasks":[],"done":[],"started":[],"notes":["The wifi password at mom's is sunflower42"]}}

Message: clean the car on monday
JSON: {{"tasks":[{{"title":"Clean the car","priority":"medium","due_date":"{monday}","due_time":null,"tags":["home"]}}],"done":[],"started":[],"notes":[]}}

Message: thanks!
JSON: {{"tasks":[],"done":[],"started":[]}}

Message: {msg}
JSON: "#,
        tomorrow = (now.date() + chrono::Duration::days(1)).format("%Y-%m-%d"),
        monday = {
            let d = now.date();
            let ahead = (7 - d.weekday().num_days_from_monday()) % 7;
            d + chrono::Duration::days(if ahead == 0 { 7 } else { ahead as i64 })
        }
        .format("%Y-%m-%d"),
    )
}

#[derive(Debug, Deserialize)]
struct ModelOut {
    #[serde(default)]
    tasks: Vec<ModelTask>,
    #[serde(default)]
    done: Vec<String>,
    #[serde(default)]
    started: Vec<String>,
    #[serde(default)]
    notes: Vec<String>,
}

#[derive(Debug, Deserialize)]
struct ModelTask {
    title: String,
    #[serde(default)]
    priority: Option<String>,
    #[serde(default)]
    due_date: Option<String>,
    #[serde(default)]
    due_time: Option<String>,
    #[serde(default)]
    tags: Vec<String>,
}

/// Reads the first JSON object in the model output and checks every field.
pub fn parse_model_json(raw: &str, now: NaiveDateTime) -> Result<ParseOutput, LlmError> {
    let start = raw.find('{').ok_or_else(|| LlmError::BadOutput("no JSON object".into()))?;
    let mut de = serde_json::Deserializer::from_str(&raw[start..]).into_iter::<ModelOut>();
    let out = de
        .next()
        .ok_or_else(|| LlmError::BadOutput("empty".into()))?
        .map_err(|e| LlmError::BadOutput(e.to_string()))?;

    let mut intents = Vec::new();
    for t in out.tasks {
        let title = t.title.trim();
        if title.is_empty() || title.chars().count() > 140 {
            return Err(LlmError::BadOutput(format!("bad title {title:?}")));
        }
        let priority = match t.priority.as_deref().map(str::to_lowercase).as_deref() {
            Some("high") => Priority::High,
            Some("medium") => Priority::Medium,
            _ => Priority::Low,
        };
        let date = match t.due_date.as_deref() {
            Some(s) if !s.is_empty() => Some(
                NaiveDate::parse_from_str(s, "%Y-%m-%d").map_err(|_| LlmError::BadOutput(format!("bad date {s}")))?,
            ),
            _ => None,
        };
        if date.is_some_and(|d| d < now.date() - chrono::Duration::days(1) || d > now.date() + chrono::Duration::days(800)) {
            return Err(LlmError::BadOutput("date out of range".into()));
        }
        let time = t.due_time.as_deref().and_then(|s| NaiveTime::parse_from_str(s, "%H:%M").ok());
        let due = match (date, time) {
            (Some(d), t) => Some(Due { date: d, time: t }),
            (None, Some(t)) => Some(Due { date: now.date(), time: Some(t) }),
            _ => None,
        };
        let tags = t
            .tags
            .into_iter()
            .map(|s| s.trim().to_lowercase())
            .filter(|s| !s.is_empty() && s.len() <= 24)
            .take(3)
            .collect();
        intents.push(Intent::Add(TaskDraft { title: title.to_string(), priority, due, tags }));
    }
    intents.extend(out.done.into_iter().filter(|q| !q.trim().is_empty()).map(|query| Intent::Complete { query }));
    intents.extend(out.started.into_iter().filter(|q| !q.trim().is_empty()).map(|query| Intent::Start { query }));
    intents.extend(out.notes.iter().filter(|n| !n.trim().is_empty()).map(|n| Intent::Note(NoteDraft::from_text(n))));
    Ok(ParseOutput { intents })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Engine, EngineLoader, LazyModel, LlmParser};
    use std::time::Duration;
    use todo_core::MessageParser;

    fn now() -> NaiveDateTime {
        NaiveDate::from_ymd_opt(2026, 12, 9).unwrap().and_hms_opt(10, 0, 0).unwrap()
    }

    #[test]
    fn prompt_has_date_and_message() {
        let p = build_prompt("call mom", now());
        assert!(p.contains("2026-12-09 (Wednesday)"));
        assert!(p.contains("2026-12-10"));
        assert!(p.trim_end().ends_with("Message: call mom\nJSON:"));
    }

    #[test]
    fn prompt_has_style_rules() {
        let style = Style { emojis: true, tidy: true, custom: "use\nGerman".into() };
        let p = build_prompt_styled("call mom", now(), &style);
        assert!(p.contains("one fitting emoji"));
        assert!(p.contains("own rules for titles: use German\n"));
        assert!(!build_prompt("x", now()).contains("emoji"));
    }

    #[test]
    fn reads_json_with_noise_around_it() {
        let raw = r#" sure! {"tasks":[{"title":"Call dentist","priority":"high","due_date":"2026-12-11","due_time":"15:00","tags":["Health"]}],"done":["tax form"]} trailing"#;
        let out = parse_model_json(raw, now()).unwrap();
        assert_eq!(out.intents.len(), 2);
        match &out.intents[0] {
            Intent::Add(d) => {
                assert_eq!(d.priority, Priority::High);
                assert_eq!(d.due.unwrap().time.unwrap().to_string(), "15:00:00");
                assert_eq!(d.tags, vec!["health"]);
            }
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn rejects_bad_output() {
        assert!(parse_model_json("no json here", now()).is_err());
        assert!(parse_model_json(r#"{"tasks":[{"title":""}]}"#, now()).is_err());
        assert!(parse_model_json(r#"{"tasks":[{"title":"x","due_date":"1999-01-01"}]}"#, now()).is_err());
    }

    struct Broken;
    impl Engine for Broken {
        fn complete(&mut self, _: &str, _: usize) -> Result<String, LlmError> {
            Ok("I am not JSON".into())
        }
    }
    struct BrokenLoader;
    impl EngineLoader for BrokenLoader {
        type Engine = Broken;
        fn load(&self) -> Result<Broken, LlmError> {
            Ok(Broken)
        }
    }

    #[test]
    fn falls_back_to_lite_rules() {
        let p = LlmParser::new(LazyModel::new(BrokenLoader, Duration::from_secs(1)));
        let (out, used_model) = p.parse_detailed("buy eggs tomorrow", now());
        assert!(!used_model);
        assert_eq!(out.intents.len(), 1);
        assert_eq!(p.parse("thanks", now()).intents.len(), 0);
    }
}
