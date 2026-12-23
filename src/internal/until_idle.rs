//! `receive_response()` with `wait_for_background_agents` set (Python
//! `ClaudeSDKClient._receive_until_idle`).

use std::sync::Arc;
use std::time::Duration;

use tokio::time::Instant;

use crate::error::Result;
use crate::internal::response::FrameInfo;
use crate::internal::runtime::{MessageQueue, Shared, StreamItem};
use crate::types::Message;

/// How long to wait for a turn's result after an `idle` that arrived inside
/// that turn (some CLI versions send `idle` just before the result).
const IDLE_RESULT_GRACE: Duration = Duration::from_secs(5);

/// One response, read until the CLI is idle. It ends:
///
/// * at the first result, if the CLI reports no session state;
/// * at a result that answers one of this response's prompts while another
///   prompt is unanswered or queued (that one is the next response's);
/// * at a result or an `idle` read between turns, once the CLI is idle. Other
///   frames never end the wait, even while the state reads `idle`;
/// * 5 seconds after an `idle`, if this response's own prompt has not started
///   a turn by then;
/// * after `interrupt()`, at an `idle` with no prompt outstanding;
/// * when a later prompt is sent, after this response's own answer was read;
/// * at the end of the stream;
/// * when the run-end ceiling passes between turns. The clock is off during a
///   turn, while the CLI waits for a permission answer, and while a
///   background agent the reader saw start is still running.
pub(crate) struct UntilIdle {
    queue: MessageQueue,
    shared: Arc<Shared>,
    /// A prompt was outstanding when the response began; set on first use.
    had_own_prompt: Option<bool>,
    /// A result was yielded and the CLI still reports it is busy.
    waiting: bool,
    /// A turn started after that result and has not ended: its result ends
    /// the wait, not an `idle` ahead of it.
    turn_open: bool,
    /// The result of one of the app's prompts was yielded.
    answered: bool,
    /// The ceiling is off because a background agent is still running.
    held_for_agent: bool,
    deadline: Option<Instant>,
    /// What the last yielded frame was. Acted on at the next poll, so that
    /// what the caller did with the message (say, sending a prompt) counts.
    yielded: Option<FrameInfo>,
    done: bool,
}

impl UntilIdle {
    pub(crate) fn new(queue: MessageQueue, shared: Arc<Shared>) -> Self {
        Self {
            queue,
            shared,
            had_own_prompt: None,
            waiting: false,
            turn_open: false,
            answered: false,
            held_for_agent: false,
            deadline: None,
            yielded: None,
            done: false,
        }
    }

    pub(crate) async fn next(&mut self) -> Option<Result<Message>> {
        let had_own_prompt = *self
            .had_own_prompt
            .get_or_insert_with(|| self.shared.prompts().has_unanswered());
        loop {
            if let Some(info) = self.yielded.take() {
                self.done |= self.after_frame(&info);
            }
            if self.done {
                return None;
            }
            // Between turns, a prompt still unanswered after this response's
            // own answer belongs to a later response.
            let stop_for_prompt = self.waiting && (self.answered || !had_own_prompt);
            let Some(item) = self
                .queue
                .receive(&self.shared, self.deadline, stop_for_prompt)
                .await
            else {
                let expired = self.deadline.is_some_and(|at| Instant::now() >= at);
                if expired && self.shared.background_agents_running() {
                    // A background agent started as the clock ran out: the
                    // ceiling does not cut one off.
                    self.deadline = None;
                    self.held_for_agent = true;
                    continue;
                }
                return None;
            };
            match item {
                StreamItem::Message { message, info } => {
                    let hidden = matches!(
                        info,
                        FrameInfo::SessionState {
                            host_only: true,
                            ..
                        }
                    );
                    self.yielded = Some(info);
                    if let Some(message) = message.filter(|_| !hidden) {
                        return Some(Ok(message));
                    }
                }
                StreamItem::ParseError { error, info } => {
                    // A malformed result still ends the response.
                    self.done = matches!(info, FrameInfo::Result(_));
                    self.yielded = Some(info);
                    return Some(Err(error));
                }
                StreamItem::Fatal(error) => {
                    self.done = true;
                    return Some(Err(error));
                }
            }
        }
    }

    /// The ceiling (or `limit`, if shorter) from now.
    fn arm(&self, limit: Option<Duration>) -> Option<Instant> {
        let seconds = match (self.shared.run_end_ceiling(), limit) {
            (Some(ceiling), Some(limit)) => Some(ceiling.min(limit)),
            (ceiling, limit) => ceiling.or(limit),
        };
        seconds.map(|seconds| Instant::now() + seconds)
    }

    /// The deadline for a wait between turns.
    fn between_turns(&mut self) -> Option<Instant> {
        self.held_for_agent = self.shared.background_agents_running();
        let blocked = self.shared.prompts().session_state() == Some("requires_action");
        if self.held_for_agent || blocked {
            return None;
        }
        self.arm(None)
    }

    /// Update the wait for a frame just handled; `true` ends the response.
    fn after_frame(&mut self, info: &FrameInfo) -> bool {
        match info {
            FrameInfo::SessionState { state, .. } => self.after_state(state.as_deref()),
            FrameInfo::Result(result) => {
                let (idle, no_state, unanswered) = {
                    let prompts = self.shared.prompts();
                    self.answered |= prompts.last_result_answered_prompt();
                    (
                        prompts.is_idle(),
                        prompts.session_state().is_none(),
                        prompts.has_unanswered(),
                    )
                };
                let more_prompts = unanswered || result.queued_turns;
                if no_state || (self.answered && more_prompts) || (idle && !more_prompts) {
                    return true;
                }
                // Background work is owed a turn, or this response's own
                // prompt is still queued behind the turn that just ended.
                self.waiting = true;
                self.turn_open = false;
                self.deadline = self.between_turns();
                if idle && !self.shared.background_agents_running() {
                    self.deadline = self.arm(Some(IDLE_RESULT_GRACE));
                }
                false
            }
            FrameInfo::MainTurn if self.waiting => {
                self.turn_open = true;
                self.deadline = None;
                false
            }
            _ => {
                if self.waiting
                    && !self.turn_open
                    && self.held_for_agent != self.shared.background_agents_running()
                {
                    // An agent started or finished between turns. The ceiling
                    // starts over in full once none is left, so the turn that
                    // handles its result is not cut short.
                    self.deadline = self.between_turns();
                }
                false
            }
        }
    }

    fn after_state(&mut self, state: Option<&str>) -> bool {
        let (unanswered, interrupted) = {
            let prompts = self.shared.prompts();
            (prompts.has_unanswered(), prompts.interrupted())
        };
        if !self.waiting {
            // interrupt() between turns stops the background agents, and the
            // CLI then goes idle without another result.
            return interrupted && state == Some("idle") && !unanswered;
        }
        match state {
            Some("idle") => {
                if !self.turn_open && (self.answered || !unanswered) {
                    return true;
                }
                // Either the open turn's result should follow at once, or
                // this idle is left over from a background turn and this
                // response's own prompt has yet to start its turn.
                self.deadline = self.arm(Some(IDLE_RESULT_GRACE));
            }
            // The CLI is waiting for a permission answer or an elicitation,
            // which the ceiling must not cut off.
            Some("requires_action") => self.deadline = None,
            _ if !self.turn_open => self.deadline = self.between_turns(),
            _ => {}
        }
        false
    }
}
