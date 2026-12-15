use crate::AiProvider;
use serde::Deserialize;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SseEvent {
    pub event: String,
    pub data: String,
}

#[derive(Debug, Default)]
pub struct SseReader {
    event: String,
    data: Option<String>,
}

impl SseReader {
    pub fn line(&mut self, line: &str) -> Option<SseEvent> {
        let line = line.strip_suffix('\n').unwrap_or(line);
        let line = line.strip_suffix('\r').unwrap_or(line);
        if line.is_empty() {
            return self.finish();
        }
        if line.starts_with(':') {
            return None;
        }
        let (field, value) = line.split_once(':').unwrap_or((line, ""));
        let value = value.strip_prefix(' ').unwrap_or(value);
        match field {
            "event" => value.clone_into(&mut self.event),
            "data" => match &mut self.data {
                Some(data) => {
                    data.push('\n');
                    data.push_str(value);
                }
                None => self.data = Some(value.to_owned()),
            },
            _ => {}
        }
        None
    }

    pub fn finish(&mut self) -> Option<SseEvent> {
        let event = std::mem::take(&mut self.event);
        Some(SseEvent {
            event,
            data: self.data.take()?,
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Piece {
    Text(String),
    Stop(String),
    Done,

    Failed(String),
    Nothing,
}

#[must_use]
pub fn piece(provider: AiProvider, event: &SseEvent) -> Piece {
    match provider {
        AiProvider::Anthropic => anthropic(event),
        AiProvider::OpenAi => openai(event),
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct AnthropicText<'a> {
    r#type: &'a str,
    #[serde(rename = "index")]
    _index: Option<u64>,
    delta: TextDelta<'a>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct TextDelta<'a> {
    r#type: &'a str,
    text: String,
}

fn anthropic(event: &SseEvent) -> Piece {
    if !event.data.contains('[')
        && let Ok(chunk) = serde_json::from_str::<AnthropicText<'_>>(&event.data)
        && chunk.r#type == "content_block_delta"
        && chunk.delta.r#type == "text_delta"
    {
        return Piece::Text(chunk.delta.text);
    }
    let Ok(json) = serde_json::from_str::<serde_json::Value>(&event.data) else {
        return if event.event == "error" {
            Piece::Failed(event.data.clone())
        } else {
            Piece::Nothing
        };
    };
    let kind = json["type"].as_str().unwrap_or(event.event.as_str());
    match kind {
        "content_block_delta" if json["delta"]["type"] == "text_delta" => json["delta"]["text"]
            .as_str()
            .map_or(Piece::Nothing, |text| Piece::Text(text.to_owned())),
        "message_delta" => json["delta"]["stop_reason"]
            .as_str()
            .map_or(Piece::Nothing, |reason| Piece::Stop(reason.to_owned())),
        "message_stop" => Piece::Done,
        "error" => Piece::Failed(event.data.clone()),
        _ => Piece::Nothing,
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct OpenAiText<'a> {
    choices: [Choice; 1],
    #[serde(rename = "id")]
    _id: Option<&'a str>,
    #[serde(rename = "object")]
    _object: Option<&'a str>,
    #[serde(rename = "created")]
    _created: Option<u64>,
    #[serde(rename = "model")]
    _model: Option<&'a str>,
    #[serde(rename = "system_fingerprint")]
    _fingerprint: Option<&'a str>,
    #[serde(rename = "error")]
    _error: Option<()>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Choice {
    delta: Content,
    #[serde(rename = "index")]
    _index: Option<u64>,
    #[serde(rename = "logprobs")]
    _logprobs: Option<()>,
    #[serde(rename = "finish_reason")]
    _finish_reason: Option<()>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Content {
    content: String,
}

fn openai(event: &SseEvent) -> Piece {
    let data = event.data.trim();
    if data == "[DONE]" {
        return Piece::Done;
    }
    if event.event != "error"
        && data
            .split_once('[')
            .is_some_and(|(_, rest)| !rest.contains('['))
        && let Ok(OpenAiText {
            choices: [choice], ..
        }) = serde_json::from_str(data)
        && !choice.delta.content.is_empty()
    {
        return Piece::Text(choice.delta.content);
    }
    let Ok(json) = serde_json::from_str::<serde_json::Value>(data) else {
        return Piece::Nothing;
    };
    if json.get("error").is_some_and(|error| !error.is_null()) || event.event == "error" {
        return Piece::Failed(data.to_owned());
    }
    let choice = &json["choices"][0];
    if let Some(text) = choice["delta"]["content"]
        .as_str()
        .filter(|text| !text.is_empty())
    {
        return Piece::Text(text.to_owned());
    }
    choice["finish_reason"]
        .as_str()
        .map_or(Piece::Nothing, |reason| Piece::Stop(reason.to_owned()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn events(text: &str) -> Vec<SseEvent> {
        let mut reader = SseReader::default();
        let mut found: Vec<SseEvent> = text
            .split_inclusive('\n')
            .filter_map(|line| reader.line(line))
            .collect();
        found.extend(reader.finish());
        found
    }

    #[test]
    fn streamed_text_respects_errors_escapes_and_alternative_choices() {
        let parse = |provider, event: &str, data: &str| {
            piece(
                provider,
                &SseEvent {
                    event: event.into(),
                    data: data.into(),
                },
            )
        };
        let one = r#"{"choices":[{"delta":{"content":"a\n\u00df"}}],"error":null}"#;
        let many = r#"{"choices":[{"delta":{"content":"first"}},{"delta":{"content":"second"}}]}"#;
        let both = r#"{"choices":[{"delta":{"content":"x"}}],"error":false}"#;
        assert_eq!(
            parse(AiProvider::OpenAi, "", one),
            Piece::Text("a\nß".into())
        );
        assert_eq!(
            parse(AiProvider::OpenAi, "error", one),
            Piece::Failed(one.into())
        );
        assert_eq!(
            parse(AiProvider::OpenAi, "", many),
            Piece::Text("first".into())
        );
        assert_eq!(
            parse(AiProvider::OpenAi, "", both),
            Piece::Failed(both.into())
        );
        let delta = r#"{"delta":{"type":"text_delta","text":"ok"}}"#;
        assert_eq!(
            parse(AiProvider::Anthropic, "content_block_delta", delta),
            Piece::Text("ok".into())
        );
        assert_eq!(
            parse(AiProvider::Anthropic, "error", delta),
            Piece::Failed(delta.into())
        );
        assert_eq!(
            parse(
                AiProvider::OpenAi,
                "",
                r#"{"choices":[{"delta":["wrong"]}]}"#
            ),
            Piece::Nothing
        );
        assert_eq!(
            parse(
                AiProvider::Anthropic,
                "",
                r#"{"type":"content_block_delta","delta":["text_delta","wrong"]}"#
            ),
            Piece::Nothing
        );
    }

    #[test]
    fn events_end_at_a_blank_line_and_join_their_data_lines() {
        let found = events(": comment\r\nevent: a\r\ndata: one\r\ndata: two\r\n\r\ndata:three\n\n");
        assert_eq!(
            found,
            [
                SseEvent {
                    event: "a".into(),
                    data: "one\ntwo".into()
                },
                SseEvent {
                    event: String::new(),
                    data: "three".into()
                },
            ]
        );
    }

    #[test]
    fn empty_data_is_distinct_from_an_event_with_no_data() {
        let found = events("event: ignored\n\ndata:\ndata: a\ndata:\n\ndata:\n\n");
        assert_eq!(found.len(), 2);
        assert_eq!(found[0].event, "");
        assert_eq!(found[0].data, "\na\n");
        assert_eq!(found[1].data, "");
    }

    #[test]
    fn a_last_event_without_a_blank_line_still_counts() {
        assert_eq!(events("data: [DONE]").len(), 1);
    }
}
