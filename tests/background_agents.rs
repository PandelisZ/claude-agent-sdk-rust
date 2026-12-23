//! `receive_response()` with `wait_for_background_agents`, and closing input
//! for a run the CLI reports without a prompt. Ports the scenarios of
//! upstream `test_receive_response_background.py` and
//! `test_resume_deferred_tool.py`.

mod support;

use claude_code_sdk_rust::{
    ClaudeAgentClient, ClaudeAgentOptions, ContentBlock, Message, MessageStream, PermissionResult,
    StreamEvent,
};
use futures::StreamExt;
use serde_json::{json, Value};
use std::time::Duration;
use support::{result_frame, session_state, MockTransport, ReadItem};

const CEILING: &str = "CLAUDE_CODE_PRINT_BG_WAIT_CEILING_MS";

fn init() -> Value {
    json!({"type": "system", "subtype": "init", "session_id": "s", "uuid": "u"})
}

fn assistant(text: &str) -> Value {
    support::assistant(text)
}

fn result(text: &str) -> Value {
    let mut frame = result_frame();
    frame["result"] = json!(text);
    frame
}

fn background_result(text: &str) -> Value {
    let mut frame = result(text);
    frame["origin"] = json!({"kind": "task-notification", "producer": "session-task"});
    frame
}

fn answering(text: &str, uuids: &[&str]) -> Value {
    let mut frame = result(text);
    frame["user_message_uuids"] = json!(uuids);
    frame
}

fn state(value: &str) -> Value {
    session_state(value, true)
}

fn task_started(id: &str) -> Value {
    json!({
        "type": "system", "subtype": "task_started", "task_id": id, "task_type": "local_agent",
        "description": "research", "uuid": "u1", "session_id": "s"
    })
}

fn task_done(id: &str) -> Value {
    json!({
        "type": "system", "subtype": "task_notification", "task_id": id, "status": "completed",
        "output_file": "/tmp/x", "summary": "done", "uuid": "u2", "session_id": "s"
    })
}

fn prompt(uuid: &str) -> Value {
    json!({"type": "user", "uuid": uuid, "message": {"role": "user", "content": uuid}})
}

fn describe(message: &Message) -> String {
    match message {
        Message::ResultMsg { result, .. } => format!("result:{}", result.as_deref().unwrap_or("")),
        Message::AssistantMsg { content, .. } => match &content.content[0] {
            ContentBlock::Text { text } => format!("assistant:{text}"),
            other => format!("{other:?}"),
        },
        Message::TaskStartedMsg { .. } => "task_started".to_string(),
        Message::TaskNotificationMsg { .. } => "task_notification".to_string(),
        other => serde_json::to_value(other)
            .ok()
            .and_then(|value| value["subtype"].as_str().map(str::to_string))
            .unwrap_or_else(|| "other".to_string()),
    }
}

/// Read a response to its end; it must end within 3 seconds.
async fn collect(stream: MessageStream) -> Vec<String> {
    tokio::time::timeout(
        Duration::from_secs(3),
        stream
            .map(|item| describe(&item.expect("message")))
            .collect::<Vec<_>>(),
    )
    .await
    .expect("the response should end")
}

fn results(seen: &[String]) -> Vec<&str> {
    seen.iter()
        .filter_map(|entry| entry.strip_prefix("result:"))
        .collect()
}

async fn send(client: &ClaudeAgentClient, message: Value) {
    client
        .query_stream(futures::stream::iter([message]))
        .await
        .unwrap();
}

async fn connect(options: ClaudeAgentOptions, transport: &MockTransport) -> ClaudeAgentClient {
    let mut client = ClaudeAgentClient::with_transport(options, transport.boxed()).unwrap();
    client.connect().await.unwrap();
    client
}

async fn waiting_client(transport: &MockTransport, ceiling_ms: &str) -> ClaudeAgentClient {
    let options = ClaudeAgentOptions::builder()
        .wait_for_background_agents(true)
        .env_var(CEILING, ceiling_ms)
        .build();
    connect(options, transport).await
}

fn push_all(transport: &MockTransport, frames: impl IntoIterator<Item = Value>) {
    for frame in frames {
        transport.push(frame);
    }
}

fn launch_turn() -> Vec<Value> {
    vec![
        state("running"),
        init(),
        task_started("t1"),
        result("LAUNCHED"),
    ]
}

/// The response must still be open after everything queued was read.
async fn assert_open(stream: &mut MessageStream, millis: u64) {
    let next = tokio::time::timeout(Duration::from_millis(millis), stream.next()).await;
    assert!(next.is_err(), "still waiting, got {next:?}");
}

#[tokio::test]
async fn waits_for_idle_after_the_background_turn() {
    let transport = MockTransport::new();
    let client = waiting_client(&transport, "0").await;
    client.query("start").await.unwrap();
    push_all(&transport, launch_turn());
    push_all(
        &transport,
        [
            task_done("t1"),
            init(),
            assistant("found X"),
            background_result("FOLLOWUP"),
            state("idle"),
        ],
    );
    assert_eq!(
        collect(client.receive_response()).await,
        [
            "init",
            "task_started",
            "result:LAUNCHED",
            "task_notification",
            "init",
            "assistant:found X",
            "result:FOLLOWUP"
        ]
    );

    client.query("next").await.unwrap();
    push_all(
        &transport,
        [state("running"), init(), result("ANSWER"), state("idle")],
    );
    assert_eq!(
        collect(client.receive_response()).await,
        ["init", "result:ANSWER"]
    );
}

#[tokio::test]
async fn an_idle_ahead_of_the_open_turns_result_does_not_end_the_wait() {
    let transport = MockTransport::new();
    let client = waiting_client(&transport, "0").await;
    client.query("start").await.unwrap();
    push_all(&transport, launch_turn());
    push_all(
        &transport,
        [
            task_done("t1"),
            init(),
            state("idle"),
            task_done("shell"),
            background_result("FOLLOWUP"),
        ],
    );
    let seen = collect(client.receive_response()).await;
    assert_eq!(results(&seen), ["LAUNCHED", "FOLLOWUP"]);
}

#[tokio::test]
async fn off_by_default_and_without_state_events_it_stops_at_the_first_result() {
    for (opted_in, reports_state) in [(false, true), (true, false)] {
        let transport = MockTransport::new();
        let options = ClaudeAgentOptions::builder()
            .wait_for_background_agents(opted_in)
            .build();
        let client = connect(options, &transport).await;
        client.query("start").await.unwrap();
        let launch = launch_turn();
        push_all(
            &transport,
            launch.into_iter().skip(usize::from(!reports_state)),
        );
        push_all(&transport, [task_done("t1"), background_result("FOLLOWUP")]);
        let seen = collect(client.receive_response()).await;
        assert_eq!(results(&seen), ["LAUNCHED"]);
        let sent = transport.lock().writes_of("user");
        assert_eq!(sent[0].get("uuid").is_some(), opted_in);
    }
}

#[tokio::test]
async fn host_only_state_frames_stay_hidden() {
    let transport = MockTransport::new();
    transport.lock().eof_when_drained = true;
    push_all(
        &transport,
        [
            state("running"),
            session_state("running", false),
            json!({"type": "command_lifecycle", "command_uuid": "x", "state": "completed"}),
            result("R"),
            state("idle"),
        ],
    );
    let client = waiting_client(&transport, "0").await;
    let seen = collect(client.receive_messages()).await;
    assert_eq!(seen, ["session_state_changed", "result:R"]);
}

#[tokio::test]
async fn back_to_back_prompts_each_get_their_own_response() {
    let transport = MockTransport::new();
    let client = waiting_client(&transport, "0").await;
    send(&client, prompt("a")).await;
    send(&client, prompt("b")).await;
    push_all(
        &transport,
        [
            state("running"),
            answering("A", &["a"]),
            answering("B", &["b"]),
            state("idle"),
        ],
    );
    assert_eq!(collect(client.receive_response()).await, ["result:A"]);
    assert_eq!(collect(client.receive_response()).await, ["result:B"]);
}

#[tokio::test]
async fn a_background_result_ahead_of_the_callers_answer_is_read_through() {
    let transport = MockTransport::new();
    let client = waiting_client(&transport, "0").await;
    send(&client, prompt("a")).await;
    push_all(
        &transport,
        [
            state("running"),
            background_result("BG"),
            state("idle"),
            state("running"),
            init(),
            answering("A", &["a"]),
            state("idle"),
        ],
    );
    let seen = collect(client.receive_response()).await;
    assert_eq!(results(&seen), ["BG", "A"]);
}

#[tokio::test]
async fn a_prompt_sent_while_waiting_ends_the_response() {
    let transport = MockTransport::new();
    let client = waiting_client(&transport, "0").await;
    client.query("start").await.unwrap();
    push_all(&transport, launch_turn());
    let mut stream = client.receive_response();
    for _ in 0..3 {
        stream.next().await.unwrap().unwrap();
    }
    assert_open(&mut stream, 50).await;

    let (rest, ()) = tokio::join!(collect(stream), async {
        client.query("next").await.unwrap();
        push_all(&transport, [task_done("t1"), init(), result("ANSWER")]);
        transport.push(state("idle"));
    });
    assert_eq!(rest, Vec::<String>::new());
    let seen = collect(client.receive_response()).await;
    assert_eq!(results(&seen), ["ANSWER"]);
}

#[tokio::test]
async fn a_dropped_prompt_does_not_stop_later_waits() {
    let transport = MockTransport::new();
    let client = waiting_client(&transport, "0").await;
    send(&client, prompt("a")).await;
    send(&client, prompt("blocked")).await;
    push_all(
        &transport,
        [
            state("running"),
            task_started("t1"),
            json!({"type": "command_lifecycle", "command_uuid": "blocked", "state": "completed"}),
            answering("A", &["a"]),
            task_done("t1"),
            init(),
            background_result("FOLLOWUP"),
            state("idle"),
        ],
    );
    let seen = collect(client.receive_response()).await;
    assert_eq!(results(&seen), ["A", "FOLLOWUP"]);
}

#[tokio::test]
async fn draining_after_an_interrupt_between_turns_ends_at_idle() {
    let transport = MockTransport::new();
    transport.lock().auto_control_responses = true;
    let client = waiting_client(&transport, "0").await;
    client.query("start").await.unwrap();
    push_all(&transport, launch_turn());
    let mut stream = client.receive_response();
    while !matches!(stream.next().await, Some(Ok(Message::ResultMsg { .. }))) {}
    drop(stream);
    client.interrupt().await.unwrap();
    push_all(&transport, [task_done("t1"), state("idle")]);
    assert_eq!(
        collect(client.receive_response()).await,
        ["task_notification"]
    );
}

#[tokio::test]
async fn the_ceiling_ends_a_wait_between_turns_only() {
    let transport = MockTransport::new();
    let client = waiting_client(&transport, "150").await;
    client.query("start").await.unwrap();
    // A turn that outlasts the ceiling is not cut off, but the wait is.
    push_all(&transport, [state("running"), result("A"), init()]);
    let mut stream = client.receive_response();
    stream.next().await.unwrap().unwrap();
    stream.next().await.unwrap().unwrap();
    assert_open(&mut stream, 300).await;
    transport.push(background_result("B"));
    assert_eq!(collect(stream).await, ["result:B"]);
}

#[tokio::test]
async fn the_ceiling_is_off_while_an_agent_or_a_permission_request_is_open() {
    let transport = MockTransport::new();
    let client = waiting_client(&transport, "100").await;
    client.query("start").await.unwrap();
    push_all(&transport, launch_turn());
    let mut stream = client.receive_response();
    for _ in 0..3 {
        stream.next().await.unwrap().unwrap();
    }
    assert_open(&mut stream, 250).await;
    transport.push(state("requires_action"));
    transport.push(task_done("t1"));
    stream.next().await.unwrap().unwrap();
    assert_open(&mut stream, 250).await;
    transport.push(state("running"));
    assert_eq!(collect(stream).await, Vec::<String>::new());
}

#[tokio::test]
async fn disconnect_and_stream_end_while_waiting_end_the_response() {
    for disconnects in [true, false] {
        let transport = MockTransport::new();
        let mut client = waiting_client(&transport, "0").await;
        client.query("start").await.unwrap();
        push_all(&transport, launch_turn());
        let mut stream = client.receive_response();
        for _ in 0..3 {
            stream.next().await.unwrap().unwrap();
        }
        if disconnects {
            client.disconnect().await.unwrap();
        } else {
            transport.push_item(ReadItem::Eof);
        }
        assert_eq!(collect(stream).await, Vec::<String>::new());
    }
}

#[tokio::test]
async fn an_error_while_waiting_is_yielded() {
    let transport = MockTransport::new();
    let client = waiting_client(&transport, "0").await;
    client.query("start").await.unwrap();
    push_all(&transport, launch_turn());
    transport.push_item(ReadItem::ProcessExit(1));
    let items: Vec<_> = client.receive_response().collect().await;
    assert_eq!(items.len(), 4);
    assert!(items[3].is_err());
}

#[tokio::test]
async fn stream_message_forwards_the_background_turn_too() {
    let transport = MockTransport::new();
    let client = waiting_client(&transport, "0").await;
    let mut events = client.stream_message("start").await.unwrap();
    push_all(&transport, launch_turn());
    push_all(
        &transport,
        [
            task_done("t1"),
            init(),
            background_result("B"),
            state("idle"),
        ],
    );
    let mut turns = 0;
    while let Some(event) = tokio::time::timeout(Duration::from_secs(3), events.recv())
        .await
        .expect("events should end")
    {
        turns += usize::from(matches!(event, StreamEvent::TurnComplete(_)));
    }
    assert_eq!(turns, 2);
}

/// Connect with an empty prompt stream and `init_response`.
async fn promptless(
    init_response: Value,
    bidirectional: bool,
) -> (MockTransport, ClaudeAgentClient) {
    let transport = MockTransport::new();
    transport.lock().init_response = Some(init_response);
    let mut options = ClaudeAgentOptions::builder();
    if bidirectional {
        options = options.can_use_tool(|_, _, _| async { Ok(PermissionResult::allow()) });
    }
    let mut client = ClaudeAgentClient::with_transport(options.build(), transport.boxed()).unwrap();
    client
        .connect_with_stream(futures::stream::empty())
        .await
        .unwrap();
    (transport, client)
}

#[tokio::test]
async fn input_stays_open_until_a_reported_run_ends() {
    for init_response in [
        json!({"resumes_deferred_tool": true}),
        json!({"session_state": "running"}),
        json!({"session_state": "requires_action"}),
    ] {
        // Either a result, or an idle with no result, ends the run.
        for end in [result("done"), state("idle")] {
            let (transport, _client) = promptless(init_response.clone(), true).await;
            tokio::time::sleep(Duration::from_millis(50)).await;
            assert!(!transport.lock().input_closed, "{init_response}");
            transport.push(end);
            transport
                .wait_until("input to close", |state| state.input_closed)
                .await;
        }
    }
}

#[tokio::test]
async fn input_closes_at_once_without_a_run_or_anything_to_answer() {
    for (init_response, bidirectional) in [
        (json!({}), true),
        (json!({"resumes_deferred_tool": "yes"}), true),
        (json!({"session_state": "idle"}), true),
        (json!({"resumes_deferred_tool": true}), false),
    ] {
        let (transport, _client) = promptless(init_response, bidirectional).await;
        transport
            .wait_until("input to close", |state| state.input_closed)
            .await;
    }
}
