//! The text that a language model says, out of the events that bring it in pieces.

use serde_json::Value;

/// What an event adds to the text: `None` when it is of something else. Known by its shape and not
/// by who sends it, because many servers speak as OpenAI's or Anthropic's do. What the model
/// thinks and what it gives to a tool are not what it says.
pub(super) fn piece_of(data: &[u8]) -> Option<String> {
    if !data.trim_ascii_start().starts_with(b"{") {
        return None;
    }
    let event: Value = serde_json::from_slice(data).ok()?;
    let text = match event.get("type").and_then(Value::as_str) {
        // Anthropic's Messages.
        Some("content_block_start") => of_type(event.get("content_block")?, "text")?.get("text"),
        Some("content_block_delta") => of_type(event.get("delta")?, "text_delta")?.get("text"),
        // OpenAI's Responses.
        Some("response.output_text.delta") => event.get("delta"),
        Some(_) | None => first_choice(&event),
    };
    text?.as_str().map(str::to_owned)
}

fn of_type<'a>(value: &'a Value, name: &str) -> Option<&'a Value> {
    (value.get("type")?.as_str()? == name).then_some(value)
}

/// OpenAI's Chat Completions, and the Completions before them. When several answers were asked for,
/// their pieces come mixed: the text is the first one's.
fn first_choice(event: &Value) -> Option<&Value> {
    let choices = event.get("choices")?.as_array()?;
    let is_first = |choice: &&Value| choice.get("index").is_none_or(|index| index == 0);
    let choice = choices.iter().find(is_first)?;
    match choice.get("delta") {
        Some(delta) => delta.get("content"),
        None => choice.get("text"),
    }
}

#[cfg(test)]
mod tests {
    use super::super::{Events, Kind};

    fn joined(stream: &str) -> Option<String> {
        let events = Events::new(Kind::ServerSent);
        for piece in stream.as_bytes().chunks(11) {
            events.write(piece).unwrap();
        }
        let text = events.joined()?;
        Some(String::from_utf8(text.bytes(0, usize::MAX).unwrap()).unwrap())
    }

    /// As the reference of each API writes it.
    #[test]
    fn the_text_of_each_kind_of_stream_is_joined() {
        let chat = r#"data: {"id":"chatcmpl-123","object":"chat.completion.chunk","choices":[{"index":0,"delta":{"role":"assistant","content":""},"logprobs":null,"finish_reason":null}]}

data: {"id":"chatcmpl-123","object":"chat.completion.chunk","choices":[{"index":0,"delta":{"content":"Hello"},"finish_reason":null}]}

data: {"id":"chatcmpl-123","object":"chat.completion.chunk","choices":[{"index":1,"delta":{"content":"Another"},"finish_reason":null}]}

data: {"id":"chatcmpl-123","object":"chat.completion.chunk","choices":[{"index":0,"delta":{"content":",\n\"wörld\" \ud83d\ude42"},"finish_reason":null}]}

data: {"id":"chatcmpl-123","object":"chat.completion.chunk","choices":[{"index":0,"delta":{"content":null,"tool_calls":[{"index":0,"function":{"arguments":"{}"}}]},"finish_reason":null}]}

data: {"id":"chatcmpl-123","object":"chat.completion.chunk","choices":[{"index":0,"delta":{},"finish_reason":"stop"}]}

data: {"id":"chatcmpl-123","object":"chat.completion.chunk","choices":[],"usage":{"total_tokens":9}}

data: [DONE]

"#;
        assert_eq!(joined(chat).as_deref(), Some("Hello,\n\"wörld\" 🙂"));

        let completion = r#"data: {"object":"text_completion","choices":[{"text":"one ","index":0}]}

data: {"object":"text_completion","choices":[{"text":"two","index":0}]}

"#;
        assert_eq!(joined(completion).as_deref(), Some("one two"));

        let responses = r#"event: response.created
data: {"type":"response.created","response":{"id":"resp_1","output":[]},"sequence_number":0}

event: response.output_text.delta
data: {"type":"response.output_text.delta","item_id":"msg_1","output_index":0,"content_index":0,"delta":"Hi","sequence_number":4}

event: response.output_text.delta
data: {"type":"response.output_text.delta","item_id":"msg_1","output_index":0,"content_index":0,"delta":" there!","sequence_number":5}

event: response.output_text.done
data: {"type":"response.output_text.done","item_id":"msg_1","output_index":0,"content_index":0,"text":"Hi there!","sequence_number":6}

"#;
        assert_eq!(joined(responses).as_deref(), Some("Hi there!"));

        let messages = r#"event: message_start
data: {"type": "message_start", "message": {"id": "msg_1", "type": "message", "role": "assistant", "content": []}}

event: content_block_start
data: {"type": "content_block_start", "index": 0, "content_block": {"type": "thinking", "thinking": "", "signature": ""}}

event: content_block_delta
data: {"type": "content_block_delta", "index": 0, "delta": {"type": "thinking_delta", "thinking": "I need to"}}

event: content_block_start
data: {"type": "content_block_start", "index": 1, "content_block": {"type": "text", "text": ""}}

event: ping
data: {"type": "ping"}

event: content_block_delta
data: {"type": "content_block_delta", "index": 1, "delta": {"type": "text_delta", "text": "Okay, let"}}

event: content_block_delta
data: {"type": "content_block_delta", "index": 1, "delta": {"type": "text_delta", "text": "'s check"}}

event: content_block_start
data: {"type": "content_block_start", "index": 2, "content_block": {"type": "tool_use", "id": "toolu_1", "name": "get_weather", "input": {}}}

event: content_block_delta
data: {"type": "content_block_delta", "index": 2, "delta": {"type": "input_json_delta", "partial_json": "{\"location\":"}}

event: message_stop
data: {"type": "message_stop"}

"#;
        assert_eq!(joined(messages).as_deref(), Some("Okay, let's check"));
    }

    #[test]
    fn events_of_something_else_have_no_text() {
        for stream in [
            "data: Hello\n\n",
            "data: {\"text\":\"a\"}\n\n",
            "data: {\"choices\":\"a\"}\n\n",
            "data: {\"choices\":[{\"delta\":{\"content\":[1]}}]}\n\n",
            "data: {\"type\":\"content_block_delta\"}\n\n",
            "data: {\"choices\":[{\"delta\":{\"content\":\n\n",
        ] {
            assert_eq!(joined(stream), None, "{stream}");
        }
    }
}
