//! Fuzzy matching of a phrase ("the tax form") to a task title ("Tax form").

use crate::task::Task;

const STOP: &[&str] = &["the", "a", "an", "my", "with", "to", "for", "of", "that", "this", "it", "task", "on", "about"];

/// Lowercase words without punctuation, stop words or a plural "s".
pub fn words(s: &str) -> Vec<String> {
    s.split(|c: char| !c.is_alphanumeric() && c != '\'')
        .map(|w| w.trim_matches('\'').to_lowercase())
        .filter(|w| !w.is_empty() && !STOP.contains(&w.as_str()))
        .map(|w| stem(&w))
        .collect()
}

/// A very small stemmer: "eggs" -> "egg", "buying" -> "buy".
fn stem(w: &str) -> String {
    if w.len() > 5 && w.ends_with("ing") {
        w[..w.len() - 3].to_string()
    } else if w.len() > 3 && w.ends_with('s') && !w.ends_with("ss") {
        w[..w.len() - 1].to_string()
    } else {
        w.to_string()
    }
}

/// Score in 0..=1: how much of the task title the query covers.
pub fn score(query: &str, title: &str) -> f64 {
    let q = words(query);
    let t = words(title);
    if q.is_empty() || t.is_empty() {
        return 0.0;
    }
    let hits = t.iter().filter(|w| q.contains(w)).count();
    let extra = q.iter().filter(|w| !t.contains(w)).count();
    (hits as f64 / t.len() as f64) - 0.1 * extra as f64
}

/// The best task for a query, if it is a good enough match.
pub fn best_match<'a>(query: &str, tasks: &[&'a Task]) -> Option<&'a Task> {
    tasks
        .iter()
        .map(|t| (score(query, &t.title), *t))
        .filter(|(s, _)| *s >= 0.5)
        .max_by(|a, b| a.0.total_cmp(&b.0))
        .map(|(_, t)| t)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scores() {
        assert!(score("the tax form", "Tax form") >= 0.99);
        assert!(score("eggs", "Buy eggs") >= 0.5);
        assert!(score("dog", "Buy eggs") <= 0.0);
        assert!(score("buying the eggs", "Buy eggs") >= 0.5);
    }
}
