use crate::docs::DocsIndex;
use crate::lint::check_code;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::io::{self, BufRead, Write};

const DEFAULT_PROTOCOL_VERSION: &str = "2024-11-05";

#[derive(Debug, Deserialize)]
struct JsonRpcRequest {
    #[allow(dead_code)]
    jsonrpc: Option<String>,
    #[serde(default)]
    id: Option<Value>,
    method: String,
    #[serde(default)]
    params: Value,
}

#[derive(Debug, Serialize)]
struct JsonRpcResponse {
    jsonrpc: &'static str,
    id: Value,
    #[serde(skip_serializing_if = "Option::is_none")]
    result: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    error: Option<JsonRpcError>,
}

#[derive(Debug, Serialize)]
struct JsonRpcError {
    code: i64,
    message: String,
}

pub struct McpServer<'a> {
    docs: &'a DocsIndex,
}

impl<'a> McpServer<'a> {
    pub fn new(docs: &'a DocsIndex) -> Self {
        Self { docs }
    }

    pub fn run_stdio(&self) -> io::Result<()> {
        let stdin = io::stdin();
        let stdout = io::stdout();
        let reader = stdin.lock();
        let writer = stdout.lock();
        self.run(reader, writer)
    }

    pub fn run<R: BufRead, W: Write>(&self, reader: R, mut writer: W) -> io::Result<()> {
        for line_res in reader.lines() {
            let line = line_res?;
            let trimmed = line.trim();
            if trimmed.is_empty() {
                continue;
            }

            let req: JsonRpcRequest = match serde_json::from_str(trimmed) {
                Ok(r) => r,
                Err(e) => {
                    let resp = JsonRpcResponse {
                        jsonrpc: "2.0",
                        id: Value::Null,
                        result: None,
                        error: Some(JsonRpcError {
                            code: -32700,
                            message: format!("Parse error: {}", e),
                        }),
                    };
                    write_json_line(&mut writer, &resp)?;
                    continue;
                }
            };

            let Some(id) = req.id else {
                continue;
            };

            let resp = self.handle_request(id, &req.method, &req.params);
            write_json_line(&mut writer, &resp)?;
        }

        Ok(())
    }

    fn handle_request(&self, id: Value, method: &str, params: &Value) -> JsonRpcResponse {
        match method {
            "initialize" => {
                let client_proto = params
                    .get("protocolVersion")
                    .and_then(|v| v.as_str())
                    .filter(|s| !s.is_empty())
                    .unwrap_or(DEFAULT_PROTOCOL_VERSION);

                JsonRpcResponse {
                    jsonrpc: "2.0",
                    id,
                    result: Some(json!({
                        "protocolVersion": client_proto,
                        "capabilities": {
                            "tools": {}
                        },
                        "serverInfo": {
                            "name": "starfallex-mcp-server",
                            "version": env!("CARGO_PKG_VERSION")
                        }
                    })),
                    error: None,
                }
            }
            "ping" => JsonRpcResponse {
                jsonrpc: "2.0",
                id,
                result: Some(json!({})),
                error: None,
            },
            "tools/list" => JsonRpcResponse {
                jsonrpc: "2.0",
                id,
                result: Some(json!({
                    "tools": tool_definitions()
                })),
                error: None,
            },
            "tools/call" => {
                let result = self.handle_tool_call(params);
                JsonRpcResponse {
                    jsonrpc: "2.0",
                    id,
                    result: Some(result),
                    error: None,
                }
            }
            _ => JsonRpcResponse {
                jsonrpc: "2.0",
                id,
                result: None,
                error: Some(JsonRpcError {
                    code: -32601,
                    message: format!("Method not found: {}", method),
                }),
            },
        }
    }

    fn handle_tool_call(&self, params: &Value) -> Value {
        let Some(name) = params.get("name").and_then(|v| v.as_str()) else {
            return tool_error("Missing required field 'name' in tools/call params");
        };
        let args = params.get("arguments").unwrap_or(&Value::Null);

        match name {
            "search_sf_docs" => {
                let Some(query) = args.get("query").and_then(|v| v.as_str()) else {
                    return tool_error("Missing required argument 'query'");
                };
                let category = args.get("category").and_then(|v| v.as_str());
                let realm = args.get("realm").and_then(|v| v.as_str());
                let limit = args
                    .get("limit")
                    .and_then(|v| v.as_u64())
                    .map(|n| n as usize)
                    .unwrap_or(15);

                let hits = self.docs.search(query, category, realm, limit);
                let text = serde_json::to_string_pretty(&hits).unwrap_or_else(|_| "[]".to_string());
                tool_ok(text)
            }
            "get_sf_item" => {
                let Some(item_name) = args.get("name").and_then(|v| v.as_str()) else {
                    return tool_error("Missing required argument 'name'");
                };
                match self.docs.get_item(item_name) {
                    Some(md) => tool_ok(md),
                    None => tool_error(&format!(
                        "StarfallEx documentation item '{}' not found",
                        item_name
                    )),
                }
            }
            "list_sf_section" => {
                let Some(section) = args.get("section").and_then(|v| v.as_str()) else {
                    return tool_error("Missing required argument 'section'");
                };
                let realm = args.get("realm").and_then(|v| v.as_str());
                match self.docs.list_section(section, realm) {
                    Ok(entries) => {
                        let text = serde_json::to_string_pretty(&entries)
                            .unwrap_or_else(|_| "[]".to_string());
                        tool_ok(text)
                    }
                    Err(e) => tool_error(&e.to_string()),
                }
            }
            "get_sf_globals" => {
                let realm = args
                    .get("realm")
                    .and_then(|v| v.as_str())
                    .unwrap_or("shared");
                let globals = self.docs.globals_for_realm(realm);
                let text =
                    serde_json::to_string_pretty(&globals).unwrap_or_else(|_| "[]".to_string());
                tool_ok(text)
            }
            "check_sf_code" => {
                let Some(code) = args.get("code").and_then(|v| v.as_str()) else {
                    return tool_error("Missing required argument 'code'");
                };
                let realm = args.get("realm").and_then(|v| v.as_str());
                match check_code(self.docs, code, realm) {
                    Ok(report) => {
                        let text = serde_json::to_string_pretty(&report)
                            .unwrap_or_else(|_| "{}".to_string());
                        tool_ok(text)
                    }
                    Err(e) => tool_error(&e.to_string()),
                }
            }
            unknown => tool_error(&format!("Unknown tool: {}", unknown)),
        }
    }
}

fn write_json_line<W: Write>(writer: &mut W, resp: &JsonRpcResponse) -> io::Result<()> {
    let serialized = serde_json::to_string(resp)
        .map_err(|e| io::Error::other(e.to_string()))?;
    writer.write_all(serialized.as_bytes())?;
    writer.write_all(b"\n")?;
    writer.flush()
}

fn tool_ok(text: String) -> Value {
    json!({
        "content": [
            {
                "type": "text",
                "text": text
            }
        ],
        "isError": false
    })
}

fn tool_error(msg: &str) -> Value {
    json!({
        "content": [
            {
                "type": "text",
                "text": msg
            }
        ],
        "isError": true
    })
}

fn tool_definitions() -> Value {
    json!([
        {
            "name": "search_sf_docs",
            "description": "Search StarfallEx documentation across libraries, types, hooks, and directives.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "query": {
                        "type": "string",
                        "description": "Search query (function name, type, hook, directive, or keyword)"
                    },
                    "category": {
                        "type": "string",
                        "enum": ["all", "library", "type", "hook", "directive"],
                        "description": "Optional category filter"
                    },
                    "realm": {
                        "type": "string",
                        "enum": ["all", "shared", "server", "client"],
                        "description": "Optional realm filter"
                    },
                    "limit": {
                        "type": "integer",
                        "minimum": 1,
                        "maximum": 100,
                        "description": "Maximum number of results to return (default 15)"
                    }
                },
                "required": ["query"]
            }
        },
        {
            "name": "get_sf_item",
            "description": "Get detailed StarfallEx documentation for a library, library function, type, type method, hook, or directive.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "name": {
                        "type": "string",
                        "description": "Exact item name (e.g., 'render', 'render.drawRect', 'Entity:localToWorld', 'PlayerEnteredVehicle', '--@shared', 'owner')"
                    }
                },
                "required": ["name"]
            }
        },
        {
            "name": "list_sf_section",
            "description": "List all items in a StarfallEx documentation section (libraries, types, hooks, directives).",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "section": {
                        "type": "string",
                        "enum": ["libraries", "types", "hooks", "directives"],
                        "description": "Section name to list"
                    },
                    "realm": {
                        "type": "string",
                        "enum": ["all", "shared", "server", "client"],
                        "description": "Optional realm filter"
                    }
                },
                "required": ["section"]
            }
        },
        {
            "name": "get_sf_globals",
            "description": "Get the list of valid StarfallEx global identifiers for a given realm.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "realm": {
                        "type": "string",
                        "enum": ["shared", "server", "client"],
                        "description": "Target realm (default: 'shared')"
                    }
                }
            }
        },
        {
            "name": "check_sf_code",
            "description": "Validate StarfallEx Lua code using directive checks and luacheck with StarfallEx-specific globals.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "code": {
                        "type": "string",
                        "description": "StarfallEx Lua source code to validate"
                    },
                    "realm": {
                        "type": "string",
                        "enum": ["shared", "server", "client"],
                        "description": "Optional realm override; if omitted, inferred from --@server / --@client / --@shared directives"
                    }
                },
                "required": ["code"]
            }
        }
    ])
}
