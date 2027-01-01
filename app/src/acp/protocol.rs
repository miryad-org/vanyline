//! Traduction pure des lignes ACP et MCP — contrat : `./protocol.sdd`.
// protocol.sdd : surface exposée attendue par le relais ACP, non câblée dans cette tâche.
#![allow(dead_code)]

use std::collections::{BTreeMap, HashMap};

use serde_json::{Map, Value};

const AUTH_REQUIRED: i64 = -32000;
const AUTH_CODE: &str = "VNL-APP-ACP-004";
const INVALID_INPUT: &str = "VNL-APP-ACP-001: invalid protocol input";

/// Effet typé produit par le traitement d'une ligne ou d'une requête.
#[derive(Debug, Clone, PartialEq)]
pub enum AcpEffect {
    /// Ligne JSON-RPC à envoyer au pair.
    Send(String),
    /// Fragment de texte du message de l'agent.
    Text(String),
    /// Appel d'outil terminé, avec son entrée et son résultat texte.
    ToolCall {
        /// Identifiant ACP de l'appel.
        call_id: String,
        /// Nom de l'outil.
        name: String,
        /// Entrée brute de l'outil.
        arguments: Value,
        /// Contenu texte du résultat.
        result: String,
        /// Vrai si l'appel a échoué ou a été interrompu.
        is_error: bool,
    },
    /// Fin de tour : annulation et code d'erreur éventuel.
    TurnEnded {
        /// Vrai si le tour a été annulé.
        cancelled: bool,
        /// Code d'échec, absent pour un tour valide ou annulé.
        error: Option<String>,
    },
    /// Demande d'exécuter le script du pad, hors de ce module pur.
    RunPad {
        /// Script Rhai à exécuter.
        script: String,
    },
    /// Erreur de protocole ou de tour, sans contenu sensible.
    Error(String),
}

#[derive(Clone, Copy)]
enum Pending {
    Initialize,
    SessionNew,
    Prompt,
}

struct OpenCall {
    name: String,
    arguments: Value,
    content: Value,
    raw_output: Value,
}

/// Client ACP sans transport : construit les requêtes et traduit les réponses.
pub struct AcpClient {
    next_id: u64,
    native_tools: bool,
    pending: HashMap<String, Pending>,
    session_id: Option<String>,
    open_calls: BTreeMap<String, OpenCall>,
}

impl AcpClient {
    /// Construit un client, avec ou sans les outils natifs de l'agent.
    #[must_use]
    pub fn new(native_tools: bool) -> Self {
        Self {
            next_id: 1,
            native_tools,
            pending: HashMap::new(),
            session_id: None,
            open_calls: BTreeMap::new(),
        }
    }

    /// Construit la ligne `initialize` de la version 1 d'ACP.
    #[must_use]
    pub fn initialize(&mut self) -> String {
        self.request(
            "initialize",
            &serde_json::json!({"protocolVersion": 1, "clientCapabilities": {}}),
            Pending::Initialize,
        )
    }

    /// Construit la ligne `session/new` pour un pont MCP stdio.
    #[must_use]
    pub fn session_new(&mut self, cwd: &str, command: &str, args: &[String]) -> String {
        let mut params = Map::new();
        params.insert("cwd".to_string(), Value::String(cwd.to_string()));
        params.insert(
            "mcpServers".to_string(),
            serde_json::json!([{
                "name": "vanyline",
                "command": command,
                "args": args,
                "env": []
            }]),
        );
        if !self.native_tools {
            params.insert(
                "_meta".to_string(),
                serde_json::json!({
                    "claudeCode": {
                        "options": {"tools": [], "settingSources": [], "skills": []},
                        "strictMcpConfig": true
                    }
                }),
            );
        }
        let params = Value::Object(params);
        self.request("session/new", &params, Pending::SessionNew)
    }

    /// Construit la ligne `session/prompt` avec un seul bloc texte.
    #[must_use]
    pub fn prompt(&mut self, session_id: &str, text: &str) -> String {
        self.request(
            "session/prompt",
            &serde_json::json!({
                "sessionId": session_id,
                "prompt": [{"type": "text", "text": text}]
            }),
            Pending::Prompt,
        )
    }

    /// Construit la notification `session/cancel`.
    #[must_use]
    pub fn cancel(session_id: &str) -> String {
        serde_json::json!({
            "jsonrpc": "2.0",
            "method": "session/cancel",
            "params": {"sessionId": session_id}
        })
        .to_string()
    }

    /// Traite une ligne reçue de l'agent et retourne les effets dans l'ordre.
    #[must_use]
    pub fn handle_line(&mut self, line: &str) -> Vec<AcpEffect> {
        let message: Value = match serde_json::from_str(line) {
            Ok(message) => message,
            Err(_) => return vec![invalid_input()],
        };
        if message.get("method").is_some() {
            return self.handle_method(&message);
        }
        if message.get("id").is_some()
            && (message.get("result").is_some() || message.get("error").is_some())
        {
            return self.handle_response(&message);
        }
        vec![invalid_input()]
    }

    /// Identifiant de session retenu par la réponse `session/new`.
    #[must_use]
    pub fn session_id(&self) -> Option<&str> {
        self.session_id.as_deref()
    }

    fn request(&mut self, method: &str, params: &Value, pending: Pending) -> String {
        let id = self.next_id;
        self.next_id = self.next_id.saturating_add(1);
        self.pending.insert(id.to_string(), pending);
        serde_json::json!({
            "jsonrpc": "2.0",
            "id": id,
            "method": method,
            "params": params
        })
        .to_string()
    }

    fn handle_method(&mut self, message: &Value) -> Vec<AcpEffect> {
        let Some(method) = message.get("method").and_then(Value::as_str) else {
            return vec![invalid_input()];
        };
        let id = message.get("id").cloned();
        match (method, id) {
            ("session/update", None) => self.handle_update(message.get("params")),
            ("session/request_permission", Some(id)) => {
                permission_response(&id, message.get("params"))
            }
            (_, None) => Vec::new(),
            (_, Some(id)) => vec![AcpEffect::Send(rpc_error(&id, -32601, "unsupported"))],
        }
    }

    fn handle_response(&mut self, message: &Value) -> Vec<AcpEffect> {
        let Some(id) = message.get("id") else {
            return vec![invalid_input()];
        };
        let Some(pending) = self.pending.remove(&id_key(id)) else {
            return Vec::new();
        };
        if let Some(error) = message.get("error") {
            return self.pending_error(pending, error);
        }
        match pending {
            Pending::Initialize => Vec::new(),
            Pending::SessionNew => {
                let Some(session_id) = message.pointer("/result/sessionId").and_then(Value::as_str)
                else {
                    return vec![invalid_input()];
                };
                self.session_id = Some(session_id.to_string());
                Vec::new()
            }
            Pending::Prompt => {
                let Some(stop_reason) = message
                    .pointer("/result/stopReason")
                    .and_then(Value::as_str)
                else {
                    return vec![invalid_input()];
                };
                match stop_reason {
                    "end_turn" => self.finish_turn(false, None),
                    "cancelled" => self.finish_turn(true, None),
                    other => self.finish_turn(false, Some(other.to_string())),
                }
            }
        }
    }

    fn pending_error(&mut self, pending: Pending, error: &Value) -> Vec<AcpEffect> {
        let code = match error.get("code").and_then(Value::as_i64) {
            Some(AUTH_REQUIRED) => AUTH_CODE.to_string(),
            Some(code) => code.to_string(),
            None => "unknown".to_string(),
        };
        match pending {
            Pending::Prompt => self.finish_turn(false, Some(code)),
            Pending::Initialize | Pending::SessionNew => vec![AcpEffect::Error(code)],
        }
    }

    fn handle_update(&mut self, params: Option<&Value>) -> Vec<AcpEffect> {
        let Some(update) = params.and_then(|params| params.get("update")) else {
            return Vec::new();
        };
        let Some(kind) = update.get("sessionUpdate").and_then(Value::as_str) else {
            return Vec::new();
        };
        match kind {
            "agent_message_chunk" => update
                .get("content")
                .and_then(|content| content.get("text"))
                .and_then(Value::as_str)
                .map(|text| vec![AcpEffect::Text(text.to_string())])
                .unwrap_or_default(),
            "tool_call" => {
                self.open_tool_call(update);
                Vec::new()
            }
            "tool_call_update" => self.update_tool_call(update),
            _ => Vec::new(),
        }
    }

    fn open_tool_call(&mut self, update: &Value) {
        let Some(call_id) = update.get("toolCallId").and_then(Value::as_str) else {
            return;
        };
        let name = update
            .get("name")
            .and_then(Value::as_str)
            .or_else(|| update.get("title").and_then(Value::as_str))
            .unwrap_or("")
            .to_string();
        self.open_calls.insert(
            call_id.to_string(),
            OpenCall {
                name,
                arguments: update
                    .get("rawInput")
                    .cloned()
                    .unwrap_or_else(|| Value::Object(Map::new())),
                content: update.get("content").cloned().unwrap_or(Value::Null),
                raw_output: update.get("rawOutput").cloned().unwrap_or(Value::Null),
            },
        );
    }

    fn update_tool_call(&mut self, update: &Value) -> Vec<AcpEffect> {
        let Some(call_id) = update.get("toolCallId").and_then(Value::as_str) else {
            return Vec::new();
        };
        {
            let Some(call) = self.open_calls.get_mut(call_id) else {
                return Vec::new();
            };
            if let Some(arguments) = update.get("rawInput") {
                call.arguments = arguments.clone();
            }
            if let Some(content) = update.get("content") {
                call.content = content.clone();
            }
            if let Some(raw_output) = update.get("rawOutput") {
                call.raw_output = raw_output.clone();
            }
            if let Some(name) = update.get("name").and_then(Value::as_str) {
                call.name = name.to_string();
            }
        }
        let Some(status) = update.get("status").and_then(Value::as_str) else {
            return Vec::new();
        };
        if status != "completed" && status != "failed" {
            return Vec::new();
        }
        let Some(call) = self.open_calls.remove(call_id) else {
            return Vec::new();
        };
        let result = update
            .get("content")
            .and_then(text_from_value)
            .or_else(|| update.get("rawOutput").and_then(text_from_value))
            .or_else(|| text_from_value(&call.content))
            .or_else(|| text_from_value(&call.raw_output))
            .unwrap_or_default();
        vec![AcpEffect::ToolCall {
            call_id: call_id.to_string(),
            name: call.name,
            arguments: call.arguments,
            result,
            is_error: status == "failed",
        }]
    }

    fn finish_turn(&mut self, cancelled: bool, error: Option<String>) -> Vec<AcpEffect> {
        let calls = std::mem::take(&mut self.open_calls);
        let mut effects: Vec<AcpEffect> = calls
            .into_iter()
            .map(|(call_id, call)| AcpEffect::ToolCall {
                call_id,
                name: call.name,
                arguments: call.arguments,
                result: "interrompu".to_string(),
                is_error: true,
            })
            .collect();
        effects.push(AcpEffect::TurnEnded { cancelled, error });
        effects
    }
}

/// Traite une ligne du pont MCP. `execution` fournit le résultat après exécution du pad.
#[must_use]
pub fn mcp_answer(
    line: &str,
    pad: &Value,
    execution: Option<Result<String, String>>,
) -> Vec<AcpEffect> {
    let message: Value = match serde_json::from_str(line) {
        Ok(message) => message,
        Err(_) => return vec![invalid_input()],
    };
    let Some(method) = message.get("method").and_then(Value::as_str) else {
        return vec![invalid_input()];
    };
    let Some(id) = message.get("id").cloned() else {
        return Vec::new();
    };
    match method {
        "initialize" => {
            let version = message
                .get("params")
                .and_then(|params| params.get("protocolVersion"))
                .cloned()
                .unwrap_or(Value::Null);
            vec![AcpEffect::Send(rpc_result(
                &id,
                &serde_json::json!({
                    "protocolVersion": version,
                    "capabilities": {"tools": {}},
                    "serverInfo": {
                        "name": "vanyline",
                        "version": env!("CARGO_PKG_VERSION")
                    }
                }),
            ))]
        }
        "tools/list" => {
            let Some(tool) = pad_tool(pad) else {
                return vec![invalid_input()];
            };
            vec![AcpEffect::Send(rpc_result(
                &id,
                &serde_json::json!({"tools": [tool]}),
            ))]
        }
        "tools/call" => mcp_tool_call(&id, message.get("params"), execution),
        _ => vec![AcpEffect::Send(rpc_error(&id, -32601, "unsupported"))],
    }
}

fn invalid_input() -> AcpEffect {
    AcpEffect::Error(INVALID_INPUT.to_string())
}

fn id_key(id: &Value) -> String {
    id.to_string()
}

fn rpc_error(id: &Value, code: i64, message: &str) -> String {
    serde_json::json!({
        "jsonrpc": "2.0",
        "id": id,
        "error": {"code": code, "message": message}
    })
    .to_string()
}

fn rpc_result(id: &Value, result: &Value) -> String {
    serde_json::json!({
        "jsonrpc": "2.0",
        "id": id,
        "result": result
    })
    .to_string()
}

fn permission_response(id: &Value, params: Option<&Value>) -> Vec<AcpEffect> {
    let options = params
        .and_then(|params| params.get("options"))
        .and_then(Value::as_array);
    let selected = options.and_then(|options| {
        options
            .iter()
            .find(|option| option.get("kind").and_then(Value::as_str) == Some("allow_once"))
            .or_else(|| {
                options.iter().find(|option| {
                    option.get("kind").and_then(Value::as_str) == Some("allow_always")
                })
            })
            .or_else(|| {
                options.iter().find(|option| {
                    option
                        .get("kind")
                        .and_then(Value::as_str)
                        .is_some_and(|kind| kind.starts_with("allow"))
                })
            })
    });
    let outcome = selected
        .and_then(|option| option.get("optionId"))
        .and_then(Value::as_str)
        .map_or_else(
            || serde_json::json!({"outcome": "cancelled"}),
            |option_id| serde_json::json!({"outcome": "selected", "optionId": option_id}),
        );
    vec![AcpEffect::Send(
        serde_json::json!({
            "jsonrpc": "2.0",
            "id": id,
            "result": {"outcome": outcome}
        })
        .to_string(),
    )]
}

fn text_from_value(value: &Value) -> Option<String> {
    match value {
        Value::String(text) => Some(text.clone()),
        Value::Array(items) => {
            let texts: Vec<String> = items.iter().filter_map(text_from_value).collect();
            (!texts.is_empty()).then(|| texts.concat())
        }
        Value::Object(_) => {
            if let Some(text) = value.get("text").and_then(Value::as_str) {
                return Some(text.to_string());
            }
            value.get("content").and_then(text_from_value)
        }
        _ => None,
    }
}

fn pad_tool(pad: &Value) -> Option<Value> {
    Some(serde_json::json!({
        "name": pad.get("name")?.as_str()?,
        "description": pad.get("description")?.as_str()?,
        "inputSchema": pad.get("parameters")?
    }))
}

fn mcp_tool_call(
    id: &Value,
    params: Option<&Value>,
    execution: Option<Result<String, String>>,
) -> Vec<AcpEffect> {
    let name = params
        .and_then(|params| params.get("name"))
        .and_then(Value::as_str);
    if name != Some("rhai_pad") {
        return vec![AcpEffect::Send(rpc_error(id, -32601, "unsupported tool"))];
    }
    let Some(script) = params
        .and_then(|params| params.get("arguments"))
        .and_then(|arguments| arguments.get("script"))
        .and_then(Value::as_str)
    else {
        return vec![AcpEffect::Send(rpc_error(id, -32602, "invalid params"))];
    };
    let (text, is_error) = match execution {
        None => {
            return vec![AcpEffect::RunPad {
                script: script.to_string(),
            }];
        }
        Some(Ok(text)) => (text, false),
        Some(Err(text)) => (text, true),
    };
    vec![AcpEffect::Send(rpc_result(
        id,
        &serde_json::json!({
            "content": [{"type": "text", "text": text}],
            "isError": is_error
        }),
    ))]
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn json(line: &str) -> Value {
        serde_json::from_str(line).expect("la ligne de test est du JSON")
    }

    fn sent(effects: &[AcpEffect]) -> Value {
        assert_eq!(effects.len(), 1, "une seule réponse attendue");
        assert!(
            matches!(effects.first(), Some(AcpEffect::Send(_))),
            "la réponse doit être une ligne à envoyer"
        );
        let AcpEffect::Send(line) = &effects[0] else {
            panic!("la réponse est une ligne à envoyer");
        };
        json(line)
    }

    fn pad() -> Value {
        json!({
            "name": "rhai_pad",
            "description": "Exécute un script du contexte",
            "parameters": {
                "type": "object",
                "properties": {"script": {"type": "string"}},
                "required": ["script"]
            }
        })
    }

    /// Scenario: un tour
    #[allow(clippy::too_many_lines)] // protocol.sdd : le Scenario « un tour » couvre le cycle complet.
    #[test]
    fn un_tour() {
        let mut client = AcpClient::new(true);
        let initialize = client.initialize();
        assert!(!initialize.is_empty(), "initialize doit être construit");
        let new_session = client.session_new(
            "/work",
            "vanyline-maint",
            &["mcp-bridge".to_string(), "socket".to_string()],
        );
        assert!(!new_session.is_empty(), "session/new doit être construit");
        let prompt = client.prompt("session-1", "Appelle le pad");
        assert!(!prompt.is_empty(), "session/prompt doit être construit");

        let initialize = json(&initialize);
        assert_eq!(initialize["id"], json!(1));
        assert_eq!(initialize["method"], json!("initialize"));
        assert_eq!(initialize["params"]["protocolVersion"], json!(1));
        assert_eq!(initialize["params"]["clientCapabilities"], json!({}));

        let new_session = json(&new_session);
        assert_eq!(new_session["id"], json!(2));
        assert_eq!(new_session["method"], json!("session/new"));
        assert_eq!(new_session["params"]["cwd"], json!("/work"));
        assert_eq!(
            new_session["params"]["mcpServers"],
            json!([{
                "name": "vanyline",
                "command": "vanyline-maint",
                "args": ["mcp-bridge", "socket"],
                "env": []
            }])
        );

        let prompt = json(&prompt);
        assert_eq!(prompt["id"], json!(3));
        assert_eq!(prompt["method"], json!("session/prompt"));
        assert_eq!(prompt["params"]["sessionId"], json!("session-1"));
        assert_eq!(
            prompt["params"]["prompt"],
            json!([{"type": "text", "text": "Appelle le pad"}])
        );

        assert!(
            client
                .handle_line(r#"{"jsonrpc":"2.0","id":1,"result":{}}"#)
                .is_empty()
        );
        assert!(
            client
                .handle_line(r#"{"jsonrpc":"2.0","id":2,"result":{"sessionId":"session-1"}}"#,)
                .is_empty()
        );
        assert_eq!(client.session_id(), Some("session-1"));

        let fragment = client.handle_line(
            &json!({
                "jsonrpc": "2.0",
                "method": "session/update",
                "params": {
                    "sessionId": "session-1",
                    "update": {
                        "sessionUpdate": "agent_message_chunk",
                        "content": {"type": "text", "text": "Bonjour "}
                    }
                }
            })
            .to_string(),
        );
        assert_eq!(fragment, vec![AcpEffect::Text("Bonjour ".to_string())]);

        assert!(
            client
                .handle_line(
                    &json!({
                        "jsonrpc": "2.0",
                        "method": "session/update",
                        "params": {
                            "update": {
                                "sessionUpdate": "tool_call",
                                "toolCallId": "call-1",
                                "name": "mcp__vanyline__rhai_pad",
                                "title": "vanyline: rhai_pad",
                                "rawInput": {}
                            }
                        }
                    })
                    .to_string(),
                )
                .is_empty()
        );
        assert!(
            client
                .handle_line(
                    &json!({
                        "jsonrpc": "2.0",
                        "method": "session/update",
                        "params": {
                            "update": {
                                "sessionUpdate": "tool_call_update",
                                "toolCallId": "call-1",
                                "rawInput": {"script": "1+1"}
                            }
                        }
                    })
                    .to_string(),
                )
                .is_empty()
        );
        let completed = client.handle_line(
            &json!({
                "jsonrpc": "2.0",
                "method": "session/update",
                "params": {
                    "update": {
                        "sessionUpdate": "tool_call_update",
                        "toolCallId": "call-1",
                        "status": "completed",
                        "content": [{
                            "type": "content",
                            "content": {"type": "text", "text": "2"}
                        }]
                    }
                }
            })
            .to_string(),
        );
        assert_eq!(
            completed,
            vec![AcpEffect::ToolCall {
                call_id: "call-1".to_string(),
                name: "mcp__vanyline__rhai_pad".to_string(),
                arguments: json!({"script": "1+1"}),
                result: "2".to_string(),
                is_error: false,
            }]
        );

        let ended =
            client.handle_line(r#"{"jsonrpc":"2.0","id":3,"result":{"stopReason":"end_turn"}}"#);
        assert_eq!(
            ended,
            vec![AcpEffect::TurnEnded {
                cancelled: false,
                error: None,
            }]
        );
    }

    /// Scenario: permission accordée
    #[test]
    fn permission_accordee() {
        let mut client = AcpClient::new(true);
        let effects = client.handle_line(
            &json!({
                "jsonrpc": "2.0",
                "id": 42,
                "method": "session/request_permission",
                "params": {
                    "options": [
                        {"optionId": "reject-id", "kind": "reject_once"},
                        {"optionId": "always-id", "kind": "allow_always"},
                        {"optionId": "once-id", "kind": "allow_once"}
                    ]
                }
            })
            .to_string(),
        );
        let response = sent(&effects);
        assert_eq!(response["id"], json!(42));
        assert_eq!(response["result"]["outcome"]["outcome"], json!("selected"));
        assert_eq!(response["result"]["outcome"]["optionId"], json!("once-id"));
    }

    /// Scenario: rien du compte n'est retenu
    #[test]
    fn rien_du_compte_n_est_retenu() {
        let mut client = AcpClient::new(true);
        let effects = client.handle_line(
            r#"{"jsonrpc":"2.0","method":"_auth/status_update","params":{"authStatus":{"account":{"email":"compte@example.invalid"}}}}"#,
        );
        assert!(
            effects.is_empty(),
            "aucun effet pour une notification de compte"
        );
    }

    /// Scenario: authentification requise
    #[test]
    fn authentification_requise() {
        let mut client = AcpClient::new(true);
        let new_session = client.session_new("/work", "vanyline-maint", &[]);
        assert!(!new_session.is_empty());
        let effects = client.handle_line(
            r#"{"jsonrpc":"2.0","id":1,"error":{"code":-32000,"message":"authentication required"}}"#,
        );
        assert!(
            effects.iter().any(|effect| matches!(
                effect,
                AcpEffect::Error(code) if code.contains("VNL-APP-ACP-004")
            )),
            "l'erreur d'authentification doit porter VNL-APP-ACP-004"
        );
    }

    /// Scenario: sans outils natifs
    #[test]
    fn sans_outils_natifs() {
        let mut client = AcpClient::new(false);
        let new_session = client.session_new("/work", "vanyline-maint", &[]);
        assert!(!new_session.is_empty());
        let new_session = json(&new_session);
        let claude = &new_session["params"]["_meta"]["claudeCode"];
        assert_eq!(
            claude["options"],
            json!({"tools": [], "settingSources": [], "skills": []})
        );
        assert_eq!(claude["strictMcpConfig"], json!(true));
    }

    /// Scenario: le pad par MCP
    #[test]
    fn le_pad_par_mcp() {
        let pad = pad();
        let initialized = mcp_answer(
            r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-01-01"}}"#,
            &pad,
            None,
        );
        let response = sent(&initialized);
        assert_eq!(response["result"]["protocolVersion"], json!("2025-01-01"));
        assert_eq!(response["result"]["capabilities"]["tools"], json!({}));

        let listed = mcp_answer(
            r#"{"jsonrpc":"2.0","id":2,"method":"tools/list","params":{}}"#,
            &pad,
            None,
        );
        let response = sent(&listed);
        assert_eq!(
            response["result"]["tools"].as_array().map(Vec::len),
            Some(1)
        );
        assert_eq!(response["result"]["tools"][0]["name"], json!("rhai_pad"));
        assert_eq!(
            response["result"]["tools"][0]["inputSchema"],
            pad["parameters"]
        );

        let call = json!({
            "jsonrpc": "2.0",
            "id": 3,
            "method": "tools/call",
            "params": {"name": "rhai_pad", "arguments": {"script": "1+1"}}
        })
        .to_string();
        assert_eq!(
            mcp_answer(&call, &pad, None),
            vec![AcpEffect::RunPad {
                script: "1+1".to_string(),
            }]
        );

        let answered = mcp_answer(&call, &pad, Some(Ok("MARQUE-7421".to_string())));
        let response = sent(&answered);
        assert_eq!(
            response["result"]["content"],
            json!([{"type": "text", "text": "MARQUE-7421"}])
        );
        assert_eq!(response["result"]["isError"], json!(false));
    }

    /// Les appels encore ouverts sont fermés en erreur avant la fin du tour.
    #[test]
    fn appels_ouverts_sont_interrompus() {
        let mut client = AcpClient::new(true);
        let prompt = client.prompt("session-1", "teste");
        assert!(!prompt.is_empty());
        assert!(
            client
                .handle_line(
                    &json!({
                        "jsonrpc": "2.0",
                        "method": "session/update",
                        "params": {"update": {
                            "sessionUpdate": "tool_call",
                            "toolCallId": "call-open",
                            "name": "Bash",
                            "title": "Terminal",
                            "rawInput": {"command": "pwd"}
                        }}
                    })
                    .to_string(),
                )
                .is_empty()
        );
        let effects =
            client.handle_line(r#"{"jsonrpc":"2.0","id":1,"result":{"stopReason":"cancelled"}}"#);
        assert_eq!(effects.len(), 2);
        assert!(matches!(
            &effects[0],
            AcpEffect::ToolCall { call_id, is_error: true, result, .. }
                if call_id == "call-open" && result == "interrompu"
        ));
        assert_eq!(
            effects[1],
            AcpEffect::TurnEnded {
                cancelled: true,
                error: None,
            }
        );
    }

    /// Le résultat final de l'appel prime sur un contenu de progression.
    #[test]
    fn resultat_final_prime_sur_le_progres() {
        let mut client = AcpClient::new(true);
        assert!(
            client
                .handle_line(
                    &json!({
                        "jsonrpc": "2.0",
                        "method": "session/update",
                        "params": {"update": {
                            "sessionUpdate": "tool_call",
                            "toolCallId": "call-bash",
                            "name": "Bash",
                            "rawInput": {}
                        }}
                    })
                    .to_string(),
                )
                .is_empty()
        );
        assert!(
            client
                .handle_line(
                    &json!({
                        "jsonrpc": "2.0",
                        "method": "session/update",
                        "params": {"update": {
                            "sessionUpdate": "tool_call_update",
                            "toolCallId": "call-bash",
                            "content": [{
                                "type": "content",
                                "content": {"type": "text", "text": "progression"}
                            }]
                        }}
                    })
                    .to_string(),
                )
                .is_empty()
        );
        let effects = client.handle_line(
            &json!({
                "jsonrpc": "2.0",
                "method": "session/update",
                "params": {"update": {
                    "sessionUpdate": "tool_call_update",
                    "toolCallId": "call-bash",
                    "status": "completed",
                    "rawOutput": "résultat final"
                }}
            })
            .to_string(),
        );
        assert_eq!(effects.len(), 1);
        assert!(matches!(
            &effects[0],
            AcpEffect::ToolCall { result, is_error: false, .. } if result == "résultat final"
        ));
    }

    /// Les requêtes inconnues receiving -32601 et les lignes illisibles donnent une erreur.
    #[test]
    fn requetes_inconnues_et_ligne_illisible() {
        let mut client = AcpClient::new(true);
        let response = sent(
            &client
                .handle_line(r#"{"jsonrpc":"2.0","id":9,"method":"session/unknown","params":{}}"#),
        );
        assert_eq!(response["error"]["code"], json!(-32601));
        assert!(
            client
                .handle_line("ceci n'est pas du JSON")
                .iter()
                .any(|effect| matches!(effect, AcpEffect::Error(_)))
        );
    }

    /// Les erreurs MCP unknown tool/method sont -32601 et les notifications sont muettes.
    #[test]
    fn mcp_erreurs_et_notifications() {
        let pad = pad();
        let unknown_method = mcp_answer(
            r#"{"jsonrpc":"2.0","id":8,"method":"unknown","params":{}}"#,
            &pad,
            None,
        );
        assert_eq!(sent(&unknown_method)["error"]["code"], json!(-32601));

        let unknown_tool = mcp_answer(
            r#"{"jsonrpc":"2.0","id":9,"method":"tools/call","params":{"name":"autre","arguments":{}}}"#,
            &pad,
            None,
        );
        assert_eq!(sent(&unknown_tool)["error"]["code"], json!(-32601));
        assert!(
            mcp_answer(
                r#"{"jsonrpc":"2.0","method":"tools/list","params":{}}"#,
                &pad,
                None,
            )
            .is_empty()
        );
    }
}
