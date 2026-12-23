//! Prompt accounting for `wait_for_background_agents` (the `read_until_idle`
//! half of Python's `Query`): which prompts are still unanswered and what
//! session state the *consumer* has read up to, as opposed to the reader,
//! which runs ahead of it.

use serde_json::Value;

/// What the accounting needs to know about one stdout frame, taken before
/// the frame is parsed into a message.
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) enum FrameInfo {
    #[default]
    Other,
    SessionState {
        state: Option<String>,
        /// Sent only because the SDK asked for it; hidden from the caller.
        host_only: bool,
    },
    /// The frame shows a main-thread turn under way.
    MainTurn,
    Result(ResultInfo),
    /// The CLI is done with this prompt, answered or not.
    PromptFinished(String),
}

#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct ResultInfo {
    /// The prompts the turn took in, if the CLI names them.
    listed: Option<Vec<String>>,
    /// The turn was started by a prompt the app sent, not by the CLI itself.
    prompted: bool,
    /// The app's prompts still queued in the CLI: each owes a turn.
    pub queued_turns: bool,
}

impl FrameInfo {
    pub(crate) fn from_frame(frame: &Value) -> Self {
        let text = |key: &str| frame.get(key).and_then(Value::as_str);
        match text("type") {
            Some("system") => match text("subtype") {
                Some("session_state_changed") => Self::SessionState {
                    state: text("state").map(str::to_string),
                    host_only: is_host_only(frame),
                },
                Some("init") => Self::MainTurn,
                _ => Self::Other,
            },
            Some("assistant" | "stream_event")
                if frame.get("parent_tool_use_id").is_none_or(Value::is_null) =>
            {
                Self::MainTurn
            }
            Some("result") => Self::Result(ResultInfo::from_frame(frame)),
            Some("command_lifecycle")
                if matches!(text("state"), Some("completed" | "cancelled" | "discarded")) =>
            {
                text("command_uuid").map_or(Self::Other, |id| Self::PromptFinished(id.to_string()))
            }
            _ => Self::Other,
        }
    }
}

pub(crate) fn is_host_only(session_state_frame: &Value) -> bool {
    session_state_frame.get("sdk_host_only") == Some(&Value::Bool(true))
}

impl ResultInfo {
    fn from_frame(frame: &Value) -> Self {
        let listed = match frame.get("user_message_uuids") {
            Some(Value::Array(ids)) => Some(
                ids.iter()
                    .filter_map(Value::as_str)
                    .map(str::to_string)
                    .collect(),
            ),
            _ => frame
                .get("user_message_uuid")
                .and_then(Value::as_str)
                .map(|id| vec![id.to_string()]),
        };
        // No origin for a prompt the app sent, `human` for one it sent with
        // an origin set; any other kind is a turn the CLI started itself.
        let prompted = match frame.get("origin") {
            Some(Value::Object(origin)) => match origin.get("kind") {
                None | Some(Value::Null) => true,
                Some(kind) => kind == "human",
            },
            _ => true,
        };
        Self {
            listed,
            prompted,
            queued_turns: frame
                .get("queued_turn_count")
                .and_then(Value::as_i64)
                .is_some_and(|count| count > 0),
        }
    }
}

struct PendingPrompt {
    uuid: String,
    /// The CLI reported that it is done with the prompt. The entry goes at
    /// the next result or idle, not at once, because the result that names a
    /// prompt taken in mid-turn comes after that report.
    finished: bool,
}

/// Updated as frames are taken off the message queue.
#[derive(Default)]
pub(crate) struct PromptTracker {
    /// `None` until a session-state frame is consumed: old CLIs send none.
    session_state: Option<String>,
    /// Prompts written and not yet answered, oldest first.
    pending: Vec<PendingPrompt>,
    written: u64,
    written_at_last_answer: u64,
    /// Whether any result so far named the prompts it answered. Once one
    /// has, only those lists count.
    results_list_prompts: bool,
    last_result_answered_prompt: bool,
    interrupted: bool,
}

impl PromptTracker {
    /// Record a prompt about to be written, giving it a `uuid` unless it has
    /// a non-empty one.
    pub(crate) fn track(&mut self, message: &mut Value) {
        let Value::Object(map) = message else {
            return;
        };
        if map.get("type").and_then(Value::as_str) != Some("user") {
            return;
        }
        let uuid = match map.get("uuid").and_then(Value::as_str) {
            Some(uuid) if !uuid.is_empty() => uuid.to_string(),
            _ => {
                let uuid = uuid::Uuid::new_v4().to_string();
                map.insert("uuid".to_string(), Value::String(uuid.clone()));
                uuid
            }
        };
        match self.pending.iter_mut().find(|prompt| prompt.uuid == uuid) {
            Some(prompt) => prompt.finished = false,
            None => self.pending.push(PendingPrompt {
                uuid,
                finished: false,
            }),
        }
        self.written += 1;
    }

    pub(crate) fn note_interrupt(&mut self) {
        self.interrupted = true;
    }

    /// Account for a frame the consumer has just taken off the queue.
    pub(crate) fn consume(&mut self, info: &FrameInfo) {
        match info {
            FrameInfo::SessionState { state, .. } => {
                self.session_state.clone_from(state);
                if self.is_idle() {
                    self.drop_finished();
                    // A CLI whose results name no prompts: it is idle and
                    // nothing was written since the last answer was read, so
                    // every earlier prompt is answered. (With lists, only
                    // they count: an idle read late can predate a prompt.)
                    if !self.results_list_prompts && self.written == self.written_at_last_answer {
                        self.pending.clear();
                    }
                }
            }
            FrameInfo::Result(result) => {
                self.interrupted = false;
                self.consume_result(result);
            }
            FrameInfo::PromptFinished(uuid) => {
                if let Some(prompt) = self.pending.iter_mut().find(|p| p.uuid == *uuid) {
                    prompt.finished = true;
                }
            }
            FrameInfo::MainTurn | FrameInfo::Other => {}
        }
    }

    fn consume_result(&mut self, result: &ResultInfo) {
        let answered = if let Some(listed) = &result.listed {
            self.results_list_prompts = true;
            let before = self.pending.len();
            self.pending.retain(|prompt| !listed.contains(&prompt.uuid));
            self.pending.len() < before
        } else if self.results_list_prompts {
            false
        } else {
            // Older CLIs name no prompts; count one per prompted result.
            if result.prompted && !self.pending.is_empty() {
                self.pending.remove(0);
            }
            result.prompted
        };
        self.last_result_answered_prompt = answered;
        if answered {
            self.written_at_last_answer = self.written;
        }
        self.drop_finished();
    }

    fn drop_finished(&mut self) {
        self.pending.retain(|prompt| !prompt.finished);
    }

    pub(crate) fn has_unanswered(&self) -> bool {
        !self.pending.is_empty()
    }

    pub(crate) fn session_state(&self) -> Option<&str> {
        self.session_state.as_deref()
    }

    pub(crate) fn is_idle(&self) -> bool {
        self.session_state() == Some("idle")
    }

    pub(crate) fn last_result_answered_prompt(&self) -> bool {
        self.last_result_answered_prompt
    }

    pub(crate) fn interrupted(&self) -> bool {
        self.interrupted
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn tracked(tracker: &mut PromptTracker, mut message: Value) -> Value {
        tracker.track(&mut message);
        message
    }

    fn consume(tracker: &mut PromptTracker, frame: Value) {
        tracker.consume(&FrameInfo::from_frame(&frame));
    }

    #[test]
    fn prompts_get_a_uuid_and_only_user_messages_count() {
        let mut tracker = PromptTracker::default();
        let own = tracked(&mut tracker, json!({"type": "user", "uuid": "mine"}));
        assert_eq!(own["uuid"], "mine");
        for uuid in [json!(""), json!(3), Value::Null] {
            let filled = tracked(&mut tracker, json!({"type": "user", "uuid": uuid}));
            assert_eq!(filled["uuid"].as_str().unwrap().len(), 36);
        }
        let other = tracked(&mut tracker, json!({"type": "control_request"}));
        assert_eq!(other, json!({"type": "control_request"}));
        assert_eq!(tracker.pending.len(), 4);
    }

    #[test]
    fn results_answer_the_prompts_they_list() {
        let mut tracker = PromptTracker::default();
        for id in ["a", "b", "c"] {
            tracked(&mut tracker, json!({"type": "user", "uuid": id}));
        }
        consume(
            &mut tracker,
            json!({"type": "result", "user_message_uuids": ["a", 4, "b"]}),
        );
        assert!(tracker.last_result_answered_prompt());
        assert_eq!(tracker.pending.len(), 1);
        // Once results list their prompts, one listing none answers none.
        consume(&mut tracker, json!({"type": "result"}));
        assert!(!tracker.last_result_answered_prompt());
        consume(
            &mut tracker,
            json!({"type": "result", "user_message_uuid": "c"}),
        );
        assert!(!tracker.has_unanswered());
    }

    #[test]
    fn unlisted_results_answer_one_prompt_unless_the_cli_started_the_turn() {
        let mut tracker = PromptTracker::default();
        tracked(&mut tracker, json!({"type": "user", "uuid": "a"}));
        consume(
            &mut tracker,
            json!({"type": "result", "origin": {"kind": "task-notification"}}),
        );
        assert!(tracker.has_unanswered());
        consume(
            &mut tracker,
            json!({"type": "result", "origin": {"kind": "human"}}),
        );
        assert!(!tracker.has_unanswered());
    }

    #[test]
    fn a_finished_prompt_goes_at_the_next_result_or_idle() {
        for next in [
            json!({"type": "result", "user_message_uuids": []}),
            json!({"type": "system", "subtype": "session_state_changed", "state": "idle"}),
        ] {
            let mut tracker = PromptTracker::default();
            tracked(&mut tracker, json!({"type": "user", "uuid": "a"}));
            consume(
                &mut tracker,
                json!({"type": "command_lifecycle", "command_uuid": "a", "state": "started"}),
            );
            consume(
                &mut tracker,
                json!({"type": "command_lifecycle", "command_uuid": "a", "state": "discarded"}),
            );
            assert!(tracker.has_unanswered());
            consume(&mut tracker, next);
            assert!(!tracker.has_unanswered());
        }
    }
}
