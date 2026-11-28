//! What a chat's session has used, as Claude Code reports it on its output stream.

use maitty_provider::SessionUsage;
use serde_json::Value;

/// Reads each output line for what it says was used. A request's own tokens come as it starts, so
/// the context is known while a turn runs; the session's totals come with its result, and Claude
/// Code restores them when it resumes a session, so they count the whole session.
#[derive(Debug, Default)]
pub struct UsageReader {
    /// The model of the latest request, whose window the context is measured against.
    model: Option<String>,
}

impl UsageReader {
    /// What this line reported, `None` when it says nothing about usage. A helper's requests are
    /// its own context, not the chat's, so they say nothing.
    pub fn read(&mut self, line: &str) -> Option<SessionUsage> {
        // Most lines are text deltas; only these two kinds are worth reading twice.
        if !line.contains("\"message_start\"") && !line.contains("\"modelUsage\"") {
            return None;
        }
        let frame: Value = serde_json::from_str(line).ok()?;
        match frame["type"].as_str()? {
            "stream_event" if frame["parent_tool_use_id"].is_null() => {
                let message = &frame["event"]["message"];
                self.model = message["model"].as_str().map(str::to_owned);
                let context_tokens = request_tokens(&message["usage"])?;
                Some(SessionUsage { context_tokens: Some(context_tokens), ..SessionUsage::default() })
            }
            "result" => {
                let models = frame["modelUsage"].as_object()?;
                let total = |key: &str| models.values().filter_map(|model| model[key].as_u64()).sum::<u64>();
                Some(SessionUsage {
                    context_tokens: None,
                    context_window: self.window(models),
                    cost: frame["total_cost_usd"].as_f64(),
                    tokens_in: Some(total("inputTokens") + total("cacheReadInputTokens") + total("cacheCreationInputTokens")),
                    tokens_out: Some(total("outputTokens")),
                })
            }
            _ => None,
        }
    }

    /// The window of the model that answered the chat itself. Claude Code may have used others
    /// beside it (a helper's, a title's), each with a window of its own.
    fn window(&self, models: &serde_json::Map<String, Value>) -> Option<u64> {
        let answered = self.model.as_deref()?;
        models
            .iter()
            .find(|(name, model)| name.as_str() == answered || model["canonicalModel"].as_str() == Some(answered))
            .or_else(|| models.iter().next().filter(|_| models.len() == 1))
            .and_then(|(_, model)| model["contextWindow"].as_u64())
    }
}

/// Everything a request sent, read from a cache or not: the conversation so far.
fn request_tokens(usage: &Value) -> Option<u64> {
    let of = |key: &str| usage[key].as_u64().unwrap_or(0);
    Some(usage["input_tokens"].as_u64()? + of("cache_read_input_tokens") + of("cache_creation_input_tokens"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_context_is_the_latest_request_and_the_totals_are_the_sessions() {
        let mut reader = UsageReader::default();
        let started = r#"{"type":"stream_event","parent_tool_use_id":null,"event":{"type":"message_start","message":{"model":"claude-opus-5-5","usage":{"input_tokens":2,"cache_creation_input_tokens":1000,"cache_read_input_tokens":18998,"output_tokens":4}}}}"#;
        assert_eq!(reader.read(started).unwrap().context_tokens, Some(20_000));
        let helper = r#"{"type":"stream_event","parent_tool_use_id":"t1","event":{"type":"message_start","message":{"model":"claude-haiku","usage":{"input_tokens":9}}}}"#;
        assert_eq!(reader.read(helper), None);
        let result = r#"{"type":"result","total_cost_usd":0.5,"modelUsage":{"claude-haiku":{"inputTokens":10,"outputTokens":1,"contextWindow":200000},"claude-opus-5-5":{"inputTokens":6,"outputTokens":8,"cacheReadInputTokens":300,"cacheCreationInputTokens":40,"contextWindow":1000000}}}"#;
        assert_eq!(
            reader.read(result).unwrap(),
            SessionUsage { context_tokens: None, context_window: Some(1_000_000), cost: Some(0.5), tokens_in: Some(356), tokens_out: Some(9) }
        );
        assert_eq!(reader.read(r#"{"type":"assistant","message":{"usage":{"input_tokens":1}}}"#), None);
    }
}
