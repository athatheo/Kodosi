use super::*;

const ID: &str = "11111111-1111-4111-8111-111111111111";
#[cfg(unix)]
const DIRECTORY: &str = "/tmp/project";
#[cfg(windows)]
const DIRECTORY: &str = r"C:\project";
#[cfg(unix)]
const WORKTREES: &str = "/tmp/branches";
#[cfg(windows)]
const WORKTREES: &str = r"C:\branches";

fn matches(schema: &Value, value: &Value) -> bool {
    if let Some(variants) = schema.get("oneOf").and_then(Value::as_array) {
        return variants
            .iter()
            .filter(|schema| matches(schema, value))
            .count()
            == 1;
    }
    if let Some(variants) = schema.get("anyOf").and_then(Value::as_array) {
        return variants.iter().any(|schema| matches(schema, value));
    }
    if let Some(expected) = schema.get("const") {
        return value == expected;
    }
    match schema["type"].as_str() {
        Some("object") => {
            let Some(object) = value.as_object() else {
                return false;
            };
            let properties = schema["properties"].as_object().unwrap();
            schema["required"]
                .as_array()
                .unwrap()
                .iter()
                .all(|key| object.contains_key(key.as_str().unwrap()))
                && object.iter().all(|(key, value)| {
                    properties
                        .get(key)
                        .is_some_and(|schema| matches(schema, value))
                })
        }
        Some("array") => value
            .as_array()
            .is_some_and(|values| values.iter().all(|value| matches(&schema["items"], value))),
        Some("string") => value.is_string(),
        Some("boolean") => value.is_boolean(),
        Some("integer") => value.is_i64() || value.is_u64(),
        Some("number") => value.is_number(),
        Some("null") => value.is_null(),
        _ => false,
    }
}

fn sample(schema: &Value) -> Value {
    if let Some(variants) = schema
        .get("oneOf")
        .or_else(|| schema.get("anyOf"))
        .and_then(Value::as_array)
    {
        return sample(&variants[0]);
    }
    if let Some(value) = schema.get("const") {
        return value.clone();
    }
    match schema["type"].as_str().unwrap() {
        "object" => Value::Object(
            schema["properties"]
                .as_object()
                .unwrap()
                .iter()
                .map(|(key, value)| (key.clone(), sample(value)))
                .collect(),
        ),
        "array" => json!([sample(&schema["items"])]),
        "string" => json!(ID),
        "boolean" => json!(true),
        "integer" | "number" => json!(1),
        "null" => Value::Null,
        other => panic!("unsupported test shape {other}"),
    }
}

fn leaves(schema: &Value) -> Vec<&Value> {
    schema.get("oneOf").and_then(Value::as_array).map_or_else(
        || vec![schema],
        |variants| variants.iter().flat_map(leaves).collect(),
    )
}

#[test]
fn the_contract_file_is_what_the_rust_definitions_give() {
    assert!(
        fs::read_to_string(contract_file()).unwrap() == rendered().unwrap(),
        "protocol/desktop-runtime.json is stale. Run: cargo run --manifest-path runtime/Cargo.toml --locked --bin protocol-gen"
    );
}

#[test]
fn every_event_schema_decodes_and_round_trips_through_serde() {
    let schema = schema::<protocol::Event>(Direction::Output, &Names::default()).unwrap();
    let variants = leaves(&schema);
    for variant in variants {
        let value = sample(variant);
        let event: protocol::Event = serde_json::from_value(value.clone())
            .unwrap_or_else(|error| panic!("{value}: {error}"));
        let mut encoded = serde_json::to_value(&event).unwrap();
        kodosi_runtime::text::render(&mut encoded, kodosi_runtime::text::Language::English);
        assert!(
            matches(&schema, &encoded),
            "event {} did not match generated schema",
            event.event.kind()
        );
        assert_eq!(encoded["type"], value["type"]);
        assert_eq!(encoded["type"], event.event.kind());
        assert_eq!(value["requestId"].as_str(), event.event.request_id());
    }
}

/// A conversation's key is a hash, wherever a command carries one.
fn key_conversations(value: &mut Value) {
    match value {
        Value::Object(fields) => {
            for (name, field) in fields {
                if name == "conversation" && field.is_string() {
                    *field = json!("ab".repeat(32));
                } else {
                    key_conversations(field);
                }
            }
        }
        Value::Array(items) => items.iter_mut().for_each(key_conversations),
        _ => {}
    }
}

#[test]
fn every_command_generated_input_shape_decodes_and_round_trips() {
    let schema = schema::<protocol::CommandEnvelope>(Direction::Input, &Names::default()).unwrap();
    for variant in leaves(&schema) {
        let mut value = sample(variant);
        let object = value.as_object_mut().unwrap();
        for (name, replacement) in [
            ("name", json!("Terminal")),
            ("username", json!("example")),
            (
                "invite",
                json!(format!("kodosi:example:{}", "ab".repeat(32))),
            ),
            ("workingDir", json!(DIRECTORY)),
            ("workingDirectory", json!(DIRECTORY)),
            ("path", json!(DIRECTORY)),
            ("paths", json!([DIRECTORY])),
            ("picture", json!(DIRECTORY)),
            ("pictures", json!([DIRECTORY])),
            ("files", json!([DIRECTORY])),
            ("promptFor", Value::Null),
            ("folder", json!(DIRECTORY)),
            ("address", json!("https://example.com")),
            ("worktrees", json!(WORKTREES)),
            ("branch", json!("fix/login")),
            ("rows", json!(24)),
            ("cols", json!(80)),
            ("cellWidthPixels", json!(10)),
            ("cellHeightPixels", json!(20)),
            ("hardware", json!("02:11:22:33:44:55")),
            (
                "sleeper",
                json!({"system":"linux","links":[{"hardware":"02:11:22:33:44:55",
                    "medium":"cable","address":"192.0.2.10","prefix":24,"wakes":"on"}]}),
            ),
        ] {
            if let Some(field) = object.get_mut(name) {
                *field = replacement;
            }
        }
        if object["type"] == "push.register" {
            object["token"] = json!("ab".repeat(32));
        }
        if object["type"] == "chat.picture" {
            object["name"] = json!("picture-0123456789abcdef.png");
        }
        if object["type"] == "codeDraft.save" {
            object["draft"]["root"] = json!(DIRECTORY);
        }
        if object["type"] == "canvas.show" {
            // Code opens independently of files, browser and screen.
            let mut target = object.clone();
            target.insert(
                "code".into(),
                json!({
                    "root": DIRECTORY, "kind":"file", "path":"src/main.rs", "from":2, "to":4
                }),
            );
            assert!(
                serde_json::from_value::<protocol::CommandEnvelope>(Value::Object(target.clone()))
                    .is_err()
            );
            for field in ["address", "screen", "browser", "paths"] {
                target.remove(field);
            }
            let command: protocol::CommandEnvelope =
                serde_json::from_value(Value::Object(target)).unwrap();
            assert!(matches(&schema, &serde_json::to_value(command).unwrap()));
            object.remove("code");
        }
        key_conversations(&mut value);
        for without in left_out(value["type"].as_str().unwrap()) {
            let mut value = value.clone();
            for name in *without {
                value[name] = Value::Null;
            }
            let command: protocol::CommandEnvelope = serde_json::from_value(value.clone())
                .unwrap_or_else(|error| panic!("{value}: {error}"));
            assert_eq!(value["type"], command.command.operation());
            assert_eq!(value["requestId"], command.command.request_id());
            assert!(matches(&schema, &serde_json::to_value(command).unwrap()));
        }
    }
}

/// What a command has to leave out, once for each way to give it.
fn left_out(command: &str) -> &'static [&'static [&'static str]] {
    match command {
        // A session starts with a command, an agent, a conversation, or like another one.
        "session.create" => &[
            &["agent", "resume", "like"],
            &["command", "resume", "like"],
            &["command", "agent", "like", "prompt", "branch"],
            &["command", "agent", "resume", "prompt"],
        ],
        _ => &[&[]],
    }
}
