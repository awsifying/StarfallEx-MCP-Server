use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Write};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};

struct McpClient {
    child: Child,
    stdin: ChildStdin,
    stdout: BufReader<ChildStdout>,
    next_id: u64,
}

impl McpClient {
    fn spawn() -> Self {
        let bin = env!("CARGO_BIN_EXE_starfallex-mcp-server");
        let mut child = Command::new(bin)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("failed to spawn starfallex-mcp-server binary");

        let stdin = child.stdin.take().expect("missing stdin");
        let stdout = BufReader::new(child.stdout.take().expect("missing stdout"));

        Self {
            child,
            stdin,
            stdout,
            next_id: 1,
        }
    }

    fn send_notification(&mut self, method: &str, params: Value) {
        let msg = json!({
            "jsonrpc": "2.0",
            "method": method,
            "params": params
        });
        let line = serde_json::to_string(&msg).unwrap();
        writeln!(self.stdin, "{}", line).unwrap();
        self.stdin.flush().unwrap();
    }

    fn call(&mut self, method: &str, params: Value) -> Value {
        let id = self.next_id;
        self.next_id += 1;
        let msg = json!({
            "jsonrpc": "2.0",
            "id": id,
            "method": method,
            "params": params
        });
        let line = serde_json::to_string(&msg).unwrap();
        writeln!(self.stdin, "{}", line).unwrap();
        self.stdin.flush().unwrap();

        let mut resp_line = String::new();
        let bytes = self.stdout.read_line(&mut resp_line).unwrap();
        assert!(bytes > 0, "MCP server closed stdout unexpectedly");
        let resp: Value = serde_json::from_str(resp_line.trim())
            .unwrap_or_else(|e| panic!("invalid JSON response '{}': {}", resp_line, e));
        assert_eq!(resp["id"], json!(id));
        resp
    }

    fn call_tool(&mut self, name: &str, arguments: Value) -> Value {
        let resp = self.call(
            "tools/call",
            json!({
                "name": name,
                "arguments": arguments
            }),
        );
        assert!(resp.get("error").is_none(), "unexpected JSON-RPC error: {}", resp);
        resp["result"].clone()
    }
}

impl Drop for McpClient {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

#[test]
fn full_mcp_stdio_session() {
    let mut client = McpClient::spawn();

    let init = client.call(
        "initialize",
        json!({
            "protocolVersion": "2024-11-05",
            "capabilities": {},
            "clientInfo": { "name": "integration-test", "version": "0.1.0" }
        }),
    );
    assert_eq!(init["result"]["protocolVersion"], "2024-11-05");
    assert_eq!(init["result"]["serverInfo"]["name"], "starfallex-mcp-server");

    client.send_notification("notifications/initialized", json!({}));

    let ping = client.call("ping", json!({}));
    assert_eq!(ping["result"], json!({}));

    let list = client.call("tools/list", json!({}));
    let tools = list["result"]["tools"].as_array().expect("tools array");
    let tool_names: Vec<&str> = tools.iter().filter_map(|t| t["name"].as_str()).collect();
    for expected in [
        "search_sf_docs",
        "get_sf_item",
        "list_sf_section",
        "get_sf_globals",
        "check_sf_code",
    ] {
        assert!(tool_names.contains(&expected), "missing tool {}", expected);
    }

    let search_rect = client.call_tool("search_sf_docs", json!({ "query": "render.drawRect" }));
    assert_eq!(search_rect["isError"], false);
    assert!(search_rect["content"][0]["text"]
        .as_str()
        .unwrap()
        .contains("render.drawRect"));

    let search_ent = client.call_tool("search_sf_docs", json!({ "query": "localToWorld" }));
    assert_eq!(search_ent["isError"], false);
    assert!(search_ent["content"][0]["text"]
        .as_str()
        .unwrap()
        .contains("Entity:localToWorld"));

    let item_method = client.call_tool("get_sf_item", json!({ "name": "Entity:localToWorld" }));
    assert_eq!(item_method["isError"], false);
    assert!(item_method["content"][0]["text"]
        .as_str()
        .unwrap()
        .contains("Entity:localToWorld"));

    let item_lib = client.call_tool("get_sf_item", json!({ "name": "render" }));
    assert_eq!(item_lib["isError"], false);
    assert!(item_lib["content"][0]["text"]
        .as_str()
        .unwrap()
        .contains("library"));

    let directives = client.call_tool("list_sf_section", json!({ "section": "directives" }));
    assert_eq!(directives["isError"], false);
    assert!(directives["content"][0]["text"]
        .as_str()
        .unwrap()
        .contains("--@shared"));

    let libraries = client.call_tool("list_sf_section", json!({ "section": "libraries" }));
    assert_eq!(libraries["isError"], false);
    assert!(libraries["content"][0]["text"]
        .as_str()
        .unwrap()
        .contains("render"));

    let globals = client.call_tool("get_sf_globals", json!({ "realm": "shared" }));
    assert_eq!(globals["isError"], false);
    let globals_text = globals["content"][0]["text"].as_str().unwrap();
    assert!(globals_text.contains("\"owner\""));
    assert!(globals_text.contains("\"render\""));

    let valid_res = client.call_tool(
        "check_sf_code",
        json!({ "code": "--@name Test\n--@shared\nlocal me = owner()\nprint(me)\n" }),
    );
    assert_eq!(valid_res["isError"], false);
    let valid_report: Value =
        serde_json::from_str(valid_res["content"][0]["text"].as_str().unwrap()).unwrap();
    assert_eq!(valid_report["ok"], true);
    assert_eq!(valid_report["error_count"], 0);
    assert_eq!(valid_report["warning_count"], 0);

    let glua_res = client.call_tool(
        "check_sf_code",
        json!({ "code": "local p = LocalPlayer()\nents.Create(\"prop_physics\")\nprint(p)\n" }),
    );
    assert_eq!(glua_res["isError"], false);
    let glua_report: Value =
        serde_json::from_str(glua_res["content"][0]["text"].as_str().unwrap()).unwrap();
    assert_eq!(glua_report["ok"], false);
    let diags = glua_report["diagnostics"].as_array().unwrap();
    assert!(diags.iter().any(|d| d["code"] == "W113"));

    let syntax_res = client.call_tool("check_sf_code", json!({ "code": "local x = \n" }));
    assert_eq!(syntax_res["isError"], false);
    let syntax_report: Value =
        serde_json::from_str(syntax_res["content"][0]["text"].as_str().unwrap()).unwrap();
    assert_eq!(syntax_report["ok"], false);
    let syntax_diags = syntax_report["diagnostics"].as_array().unwrap();
    assert!(syntax_diags.iter().any(|d| d["code"] == "E011"));

    let sf_res = client.call_tool(
        "check_sf_code",
        json!({ "code": "--@client\nlocal me = owner()\nrender.DrawRect(0, 0, 10, 10)\nprint(me:GetPos())\n" }),
    );
    assert_eq!(sf_res["isError"], false);
    let sf_report: Value =
        serde_json::from_str(sf_res["content"][0]["text"].as_str().unwrap()).unwrap();
    assert_eq!(sf_report["ok"], false);
    let sf_diags = sf_report["diagnostics"].as_array().unwrap();
    assert!(sf_diags.iter().any(|d| d["code"] == "SF101"));
    assert!(sf_diags.iter().any(|d| d["code"] == "SF102"));

    let unknown = client.call("unknown/method", json!({}));
    assert_eq!(unknown["error"]["code"], -32601);
}
