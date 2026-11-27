//! One entry point for the ViaForm pro commands. Filled in by the pro integration step.

use serde_json::{Value, json};

/// Runs one command: `{"ok": value}` or `{"error": {"code", "message"}}`.
pub fn run(id: &str, _params: &Value) -> Value {
    json!({"error": {"code": "unknown_command", "message": format!("unknown command {id}")}})
}

/// Every command with its schema.
pub fn schemas() -> Value {
    json!({"commands": []})
}
