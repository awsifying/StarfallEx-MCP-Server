use crate::docs::{DocsIndex, HookCheck, MemberCheck};
use serde::Serialize;
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::process::Command;
use tempfile::TempDir;

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct Diagnostic {
    pub line: usize,
    pub column: usize,
    pub code: String,
    pub severity: String,
    pub message: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct LintReport {
    pub ok: bool,
    pub realm: String,
    pub luacheck_available: bool,
    pub error_count: usize,
    pub warning_count: usize,
    pub diagnostics: Vec<Diagnostic>,
}

pub fn check_code(
    docs: &DocsIndex,
    code: &str,
    realm_override: Option<&str>,
) -> Result<LintReport, String> {
    let custom_bin = std::env::var("STARFALL_LUACHECK_BIN")
        .ok()
        .filter(|s| !s.trim().is_empty());
    check_code_with_luacheck(docs, code, realm_override, custom_bin.as_deref())
}

pub fn check_code_with_luacheck(
    docs: &DocsIndex,
    code: &str,
    realm_override: Option<&str>,
    luacheck_bin_override: Option<&str>,
) -> Result<LintReport, String> {
    let mut diagnostics = Vec::new();
    let known_directives = docs.directive_names();

    let mut has_server = false;
    let mut has_client = false;
    let mut has_shared = false;

    for (idx, raw_line) in code.lines().enumerate() {
        let line_num = idx + 1;
        let trimmed = raw_line.trim_start();
        if let Some(rest) = trimmed.strip_prefix("--@") {
            let dir_name: String = rest
                .chars()
                .take_while(|c| c.is_ascii_alphanumeric() || *c == '_')
                .collect();
            if dir_name.is_empty() {
                continue;
            }
            let lower = dir_name.to_ascii_lowercase();
            match lower.as_str() {
                "server" => has_server = true,
                "client" => has_client = true,
                "shared" => has_shared = true,
                _ => {}
            }
            if !known_directives.contains(&lower) {
                let col = raw_line.find("--@").map(|i| i + 1).unwrap_or(1);
                diagnostics.push(Diagnostic {
                    line: line_num,
                    column: col,
                    code: "SF001".to_string(),
                    severity: "warning".to_string(),
                    message: format!("Unknown StarfallEx directive '--@{}'", dir_name),
                });
            }
        }
    }

    if has_server && has_client {
        diagnostics.push(Diagnostic {
            line: 1,
            column: 1,
            code: "SF002".to_string(),
            severity: "error".to_string(),
            message: "Conflicting realm directives: both '--@server' and '--@client' are present"
                .to_string(),
        });
    }

    let effective_realm = match realm_override
        .map(|r| r.trim().to_ascii_lowercase())
        .filter(|r| !r.is_empty())
    {
        Some(r) if matches!(r.as_str(), "shared" | "server" | "client") => r,
        Some(other) => {
            return Err(format!(
                "Invalid realm '{}'. Expected one of: shared, server, client",
                other
            ));
        }
        None => {
            if has_server && !has_client {
                "server".to_string()
            } else if has_client && !has_server {
                "client".to_string()
            } else if has_shared {
                "shared".to_string()
            } else {
                "shared".to_string()
            }
        }
    };

    diagnostics.extend(run_starfall_static_checks(docs, code, &effective_realm));

    let luacheck_available = match find_luacheck(luacheck_bin_override) {
        Some(bin_path) => match run_luacheck(docs, code, &effective_realm, &bin_path) {
            Ok(luacheck_diags) => {
                diagnostics.extend(luacheck_diags);
                true
            }
            Err(e) => return Err(e),
        },
        None => {
            diagnostics.push(Diagnostic {
                line: 1,
                column: 1,
                code: "SF000".to_string(),
                severity: "warning".to_string(),
                message: "luacheck is not installed or not found on PATH; Lua syntax/globals check was skipped (StarfallEx static checks still ran). Install via: luarocks install luacheck".to_string(),
            });
            false
        }
    };

    diagnostics.sort_by(|a, b| a.line.cmp(&b.line).then_with(|| a.column.cmp(&b.column)));

    let error_count = diagnostics.iter().filter(|d| d.severity == "error").count();
    let warning_count = diagnostics.iter().filter(|d| d.severity == "warning").count();

    Ok(LintReport {
        ok: error_count == 0 && warning_count == 0,
        realm: effective_realm,
        luacheck_available,
        error_count,
        warning_count,
        diagnostics,
    })
}

fn run_starfall_static_checks(
    docs: &DocsIndex,
    code: &str,
    effective_realm: &str,
) -> Vec<Diagnostic> {
    let mut diags = Vec::new();
    let no_comments = strip_lua_comments(code);
    let masked = mask_lua_strings(&no_comments);

    check_library_members(docs, &masked, effective_realm, &mut diags);
    check_type_methods(docs, &masked, &mut diags);
    check_hooks_and_hot_bodies(docs, &no_comments, &masked, effective_realm, &mut diags);
    check_cpu_timers(&masked, &mut diags);
    check_net_protocol(&no_comments, &masked, effective_realm, &mut diags);

    diags
}

fn check_library_members(
    docs: &DocsIndex,
    masked: &str,
    effective_realm: &str,
    diags: &mut Vec<Diagnostic>,
) {
    let bytes = masked.as_bytes();
    let len = bytes.len();
    let mut i = 0;

    while i < len {
        if is_ident_start(bytes[i]) {
            let start = i;
            let prev_is_accessor = start > 0
                && (bytes[start - 1] == b'.'
                    || bytes[start - 1] == b':'
                    || is_ident_char(bytes[start - 1]));

            while i < len && is_ident_char(bytes[i]) {
                i += 1;
            }
            let lib = &masked[start..i];

            if !prev_is_accessor && i < len && bytes[i] == b'.' {
                let dot_pos = i;
                let mem_start = dot_pos + 1;
                if mem_start < len && is_ident_start(bytes[mem_start]) {
                    let mut mem_end = mem_start;
                    while mem_end < len && is_ident_char(bytes[mem_end]) {
                        mem_end += 1;
                    }
                    let member = &masked[mem_start..mem_end];
                    let (line, col) = offset_to_line_col(masked, start);

                    match docs.library_member_check(lib, member) {
                        MemberCheck::NotALibrary => {}
                        MemberCheck::WrongCase { suggestion, .. } => {
                            diags.push(Diagnostic {
                                line,
                                column: col,
                                code: "SF101".to_string(),
                                severity: "error".to_string(),
                                message: format!(
                                    "Unknown StarfallEx function/field '{}.{}' (did you mean '{}.{}'?)",
                                    lib, member, lib, suggestion
                                ),
                            });
                        }
                        MemberCheck::Unknown => {
                            diags.push(Diagnostic {
                                line,
                                column: col,
                                code: "SF101".to_string(),
                                severity: "error".to_string(),
                                message: format!(
                                    "Unknown StarfallEx library member '{}.{}'",
                                    lib, member
                                ),
                            });
                        }
                        MemberCheck::Found { realm } => {
                            if realms_conflict(effective_realm, &realm) {
                                diags.push(Diagnostic {
                                    line,
                                    column: col,
                                    code: "SF105".to_string(),
                                    severity: "error".to_string(),
                                    message: format!(
                                        "'{}.{}' is {}-only and cannot be used in a '--@{}' script",
                                        lib, member, realm, effective_realm
                                    ),
                                });
                            }
                        }
                    }
                    i = mem_end;
                    continue;
                }
            }
        } else {
            i += 1;
        }
    }
}

fn check_type_methods(docs: &DocsIndex, masked: &str, diags: &mut Vec<Diagnostic>) {
    let bytes = masked.as_bytes();
    let len = bytes.len();
    let mut i = 0;

    while i < len {
        if bytes[i] == b':' {
            if (i > 0 && bytes[i - 1] == b':') || (i + 1 < len && bytes[i + 1] == b':') {
                i += 1;
                continue;
            }
            let mem_start = i + 1;
            if mem_start < len && is_ident_start(bytes[mem_start]) {
                let mut mem_end = mem_start;
                while mem_end < len && is_ident_char(bytes[mem_end]) {
                    mem_end += 1;
                }
                let method = &masked[mem_start..mem_end];
                let mut look = mem_end;
                while look < len && bytes[look].is_ascii_whitespace() {
                    look += 1;
                }
                if look < len && bytes[look] == b'(' {
                    if let Some(suggestion) = docs.type_method_case_suggestion(method) {
                        let (line, col) = offset_to_line_col(masked, mem_start);
                        diags.push(Diagnostic {
                            line,
                            column: col,
                            code: "SF102".to_string(),
                            severity: "error".to_string(),
                            message: format!(
                                "Invalid StarfallEx method casing ':{}' (did you mean ':{}'?)",
                                method, suggestion
                            ),
                        });
                    }
                }
                i = mem_end;
                continue;
            }
        }
        i += 1;
    }
}

fn check_hooks_and_hot_bodies(
    docs: &DocsIndex,
    no_comments: &str,
    masked: &str,
    effective_realm: &str,
    diags: &mut Vec<Diagnostic>,
) {
    let mut search_from = 0;
    while let Some(rel) = masked[search_from..].find("hook.add") {
        let pos = search_from + rel;
        search_from = pos + 8;

        if pos > 0 && is_ident_char(masked.as_bytes()[pos - 1]) {
            continue;
        }
        let after = skip_ws(no_comments, pos + 8);
        if !no_comments[after..].starts_with('(') {
            continue;
        }
        let arg_start = skip_ws(no_comments, after + 1);
        let Some((hook_name, after_str)) = parse_lua_string_literal(no_comments, arg_start) else {
            continue;
        };

        let (line, col) = offset_to_line_col(no_comments, arg_start);
        match docs.hook_check(&hook_name) {
            HookCheck::GluaAlias { suggestion } => {
                diags.push(Diagnostic {
                    line,
                    column: col,
                    code: "SF103".to_string(),
                    severity: "error".to_string(),
                    message: format!(
                        "GLua hook '{}' does not exist in StarfallEx (did you mean '{}'?)",
                        hook_name, suggestion
                    ),
                });
            }
            HookCheck::Found { realm } => {
                if realms_conflict(effective_realm, &realm) {
                    diags.push(Diagnostic {
                        line,
                        column: col,
                        code: "SF104".to_string(),
                        severity: "error".to_string(),
                        message: format!(
                            "Hook '{}' is {}-only and cannot be used in a '--@{}' script",
                            hook_name, realm, effective_realm
                        ),
                    });
                }
            }
            HookCheck::Unknown => {}
        }

        let lower_hook = hook_name.to_ascii_lowercase();
        if matches!(
            lower_hook.as_str(),
            "think" | "tick" | "render" | "drawhud" | "renderoffscreen"
        ) {
            if let Some((body_start, body_end)) = find_callback_function_body(masked, after_str) {
                let body = &masked[body_start..body_end];

                for expensive in [
                    "render.createFont",
                    "render.createRenderTarget",
                    "material.create",
                    "mesh.createFromTable",
                ] {
                    if let Some(rel_exp) = body.find(expensive) {
                        let (el, ec) = offset_to_line_col(masked, body_start + rel_exp);
                        diags.push(Diagnostic {
                            line: el,
                            column: ec,
                            code: "SF201".to_string(),
                            severity: "warning".to_string(),
                            message: format!(
                                "Expensive resource creation '{}' inside hot hook '{}'; create it once outside the hook to avoid CPU/resource limits",
                                expensive, hook_name
                            ),
                        });
                    }
                }

                if let Some(rel_net) = body.find("net.start") {
                    let has_guard = body.contains("net.getBytesLeft")
                        || body.contains("net.getBitsLeft")
                        || body.contains("timer.curtime");
                    if !has_guard {
                        let (nl, nc) = offset_to_line_col(masked, body_start + rel_net);
                        diags.push(Diagnostic {
                            line: nl,
                            column: nc,
                            code: "SF301".to_string(),
                            severity: "warning".to_string(),
                            message: format!(
                                "Calling 'net.start' inside hot hook '{}' without 'net.getBytesLeft()' or rate-limiting can exceed StarfallEx net limits",
                                hook_name
                            ),
                        });
                    }
                }
            }
        }
    }
}

fn check_cpu_timers(masked: &str, diags: &mut Vec<Diagnostic>) {
    let has_quota_check = masked.contains("quotaAverage")
        || masked.contains("quotaUsed")
        || masked.contains("quotaMax");
    if has_quota_check {
        return;
    }

    let mut search_from = 0;
    while let Some(rel) = masked[search_from..].find("timer.create") {
        let pos = search_from + rel;
        search_from = pos + 12;
        if let Some(open_rel) = masked[pos..].find('(') {
            let args_start = pos + open_rel + 1;
            let end_line = masked[args_start..]
                .find('\n')
                .map(|n| args_start + n)
                .unwrap_or(masked.len());
            let snippet: String = masked[args_start..end_line]
                .chars()
                .filter(|c| !c.is_ascii_whitespace())
                .collect();
            if snippet.contains(",0,0,") {
                let (line, col) = offset_to_line_col(masked, pos);
                diags.push(Diagnostic {
                    line,
                    column: col,
                    code: "SF202".to_string(),
                    severity: "warning".to_string(),
                    message: "0-second repeating timer detected without CPU quota check ('quotaAverage()' / 'quotaUsed()')".to_string(),
                });
            }
        }
    }
}

fn check_net_protocol(
    no_comments: &str,
    masked: &str,
    effective_realm: &str,
    diags: &mut Vec<Diagnostic>,
) {
    let has_net_start = masked.contains("net.start");
    let has_net_send = masked.contains("net.send");
    let has_net_write = masked.contains("net.write");

    if has_net_start && !has_net_send {
        if let Some(pos) = masked.find("net.start") {
            let (line, col) = offset_to_line_col(masked, pos);
            diags.push(Diagnostic {
                line,
                column: col,
                code: "SF302".to_string(),
                severity: "warning".to_string(),
                message: "'net.start()' is called without a corresponding 'net.send()'".to_string(),
            });
        }
    } else if has_net_write && !has_net_start {
        if let Some(pos) = masked.find("net.write") {
            let (line, col) = offset_to_line_col(masked, pos);
            diags.push(Diagnostic {
                line,
                column: col,
                code: "SF302".to_string(),
                severity: "warning".to_string(),
                message: "'net.write*' is called without 'net.start()'".to_string(),
            });
        }
    }

    if effective_realm == "shared" {
        let sent = extract_call_first_string_args(no_comments, masked, "net.start");
        let received: HashSet<String> =
            extract_call_first_string_args(no_comments, masked, "net.receive")
                .into_iter()
                .map(|(name, _)| name)
                .collect();

        if !sent.is_empty() && !received.is_empty() {
            for (msg_name, pos) in sent {
                if !received.contains(&msg_name) {
                    let (line, col) = offset_to_line_col(no_comments, pos);
                    diags.push(Diagnostic {
                        line,
                        column: col,
                        code: "SF303".to_string(),
                        severity: "warning".to_string(),
                        message: format!(
                            "'net.start(\"{}\")' has no matching 'net.receive(\"{}\", ...)' in this shared script",
                            msg_name, msg_name
                        ),
                    });
                }
            }
        }
    }
}

fn extract_call_first_string_args(
    no_comments: &str,
    masked: &str,
    call_name: &str,
) -> Vec<(String, usize)> {
    let mut results = Vec::new();
    let mut search_from = 0;
    while let Some(rel) = masked[search_from..].find(call_name) {
        let pos = search_from + rel;
        search_from = pos + call_name.len();
        if pos > 0 && is_ident_char(masked.as_bytes()[pos - 1]) {
            continue;
        }
        let after = skip_ws(no_comments, pos + call_name.len());
        if !no_comments[after..].starts_with('(') {
            continue;
        }
        let arg_start = skip_ws(no_comments, after + 1);
        if let Some((lit, _)) = parse_lua_string_literal(no_comments, arg_start) {
            results.push((lit, arg_start));
        }
    }
    results
}

fn find_callback_function_body(masked: &str, start: usize) -> Option<(usize, usize)> {
    let slice = &masked[start..];
    let fn_rel = slice.find("function")?;
    let fn_pos = start + fn_rel;
    if fn_rel > 200 {
        return None;
    }
    let open_paren = masked[fn_pos..].find('(')? + fn_pos;
    let close_paren = masked[open_paren..].find(')')? + open_paren;
    let body_start = close_paren + 1;

    let mut depth: i32 = 1;
    let bytes = masked.as_bytes();
    let len = bytes.len();
    let mut i = body_start;

    while i < len {
        if is_ident_start(bytes[i]) {
            let kw_start = i;
            let prev_is_accessor = kw_start > 0
                && (bytes[kw_start - 1] == b'.' || bytes[kw_start - 1] == b':');
            while i < len && is_ident_char(bytes[i]) {
                i += 1;
            }
            if prev_is_accessor {
                continue;
            }
            match &masked[kw_start..i] {
                "function" | "if" | "for" | "while" | "repeat" => depth += 1,
                "end" | "until" => {
                    depth -= 1;
                    if depth == 0 {
                        return Some((body_start, kw_start));
                    }
                }
                _ => {}
            }
        } else {
            i += 1;
        }
    }

    Some((body_start, len))
}

fn realms_conflict(script_realm: &str, item_realm: &str) -> bool {
    (script_realm == "server" && item_realm == "client")
        || (script_realm == "client" && item_realm == "server")
}

fn strip_lua_comments(code: &str) -> String {
    let bytes = code.as_bytes();
    let len = bytes.len();
    let mut out = bytes.to_vec();
    let mut i = 0;

    while i < len {
        if bytes[i] == b'"' || bytes[i] == b'\'' {
            let quote = bytes[i];
            i += 1;
            while i < len {
                if bytes[i] == b'\\' {
                    i = (i + 2).min(len);
                    continue;
                }
                if bytes[i] == quote {
                    i += 1;
                    break;
                }
                i += 1;
            }
            continue;
        }
        if bytes[i] == b'[' {
            if let Some((eq_count, content_start)) = match_long_bracket(bytes, i) {
                i = find_long_bracket_end(bytes, content_start, eq_count);
                continue;
            }
        }
        if i + 1 < len && bytes[i] == b'-' && bytes[i + 1] == b'-' {
            let comment_start = i;
            if let Some((eq_count, content_start)) = match_long_bracket(bytes, i + 2) {
                let comment_end = find_long_bracket_end(bytes, content_start, eq_count);
                for b in &mut out[comment_start..comment_end] {
                    if *b != b'\n' && *b != b'\r' {
                        *b = b' ';
                    }
                }
                i = comment_end;
            } else {
                while i < len && bytes[i] != b'\n' && bytes[i] != b'\r' {
                    out[i] = b' ';
                    i += 1;
                }
            }
            continue;
        }
        i += 1;
    }

    String::from_utf8(out).unwrap_or_else(|_| code.to_string())
}

fn mask_lua_strings(code_no_comments: &str) -> String {
    let bytes = code_no_comments.as_bytes();
    let len = bytes.len();
    let mut out = bytes.to_vec();
    let mut i = 0;

    while i < len {
        if bytes[i] == b'"' || bytes[i] == b'\'' {
            let quote = bytes[i];
            out[i] = b' ';
            i += 1;
            while i < len {
                if bytes[i] == b'\\' {
                    out[i] = b' ';
                    if i + 1 < len && bytes[i + 1] != b'\n' && bytes[i + 1] != b'\r' {
                        out[i + 1] = b' ';
                    }
                    i = (i + 2).min(len);
                    continue;
                }
                let ch = bytes[i];
                if ch != b'\n' && ch != b'\r' {
                    out[i] = b' ';
                }
                i += 1;
                if ch == quote {
                    break;
                }
            }
            continue;
        }
        if bytes[i] == b'[' {
            if let Some((eq_count, content_start)) = match_long_bracket(bytes, i) {
                let end = find_long_bracket_end(bytes, content_start, eq_count);
                for b in &mut out[i..end] {
                    if *b != b'\n' && *b != b'\r' {
                        *b = b' ';
                    }
                }
                i = end;
                continue;
            }
        }
        i += 1;
    }

    String::from_utf8(out).unwrap_or_else(|_| code_no_comments.to_string())
}

fn match_long_bracket(bytes: &[u8], start: usize) -> Option<(usize, usize)> {
    if start >= bytes.len() || bytes[start] != b'[' {
        return None;
    }
    let mut i = start + 1;
    let mut eq_count = 0;
    while i < bytes.len() && bytes[i] == b'=' {
        eq_count += 1;
        i += 1;
    }
    if i < bytes.len() && bytes[i] == b'[' {
        Some((eq_count, i + 1))
    } else {
        None
    }
}

fn find_long_bracket_end(bytes: &[u8], mut i: usize, eq_count: usize) -> usize {
    let len = bytes.len();
    while i < len {
        if bytes[i] == b']' {
            let mut j = i + 1;
            let mut eq = 0;
            while j < len && bytes[j] == b'=' && eq < eq_count {
                eq += 1;
                j += 1;
            }
            if eq == eq_count && j < len && bytes[j] == b']' {
                return j + 1;
            }
        }
        i += 1;
    }
    len
}

fn parse_lua_string_literal(s: &str, start: usize) -> Option<(String, usize)> {
    let bytes = s.as_bytes();
    if start >= bytes.len() {
        return None;
    }
    let quote = bytes[start];
    if quote != b'"' && quote != b'\'' {
        return None;
    }
    let mut out = String::new();
    let mut i = start + 1;
    while i < bytes.len() {
        if bytes[i] == b'\\' && i + 1 < bytes.len() {
            out.push(bytes[i + 1] as char);
            i += 2;
            continue;
        }
        if bytes[i] == quote {
            return Some((out, i + 1));
        }
        out.push(bytes[i] as char);
        i += 1;
    }
    None
}

fn skip_ws(s: &str, mut i: usize) -> usize {
    let bytes = s.as_bytes();
    while i < bytes.len() && bytes[i].is_ascii_whitespace() {
        i += 1;
    }
    i
}

fn is_ident_start(b: u8) -> bool {
    b.is_ascii_alphabetic() || b == b'_'
}

fn is_ident_char(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_'
}

fn offset_to_line_col(s: &str, offset: usize) -> (usize, usize) {
    let prefix = &s[..offset.min(s.len())];
    let line = prefix.bytes().filter(|&b| b == b'\n').count() + 1;
    let col = match prefix.rfind('\n') {
        Some(nl) => offset - nl,
        None => offset + 1,
    };
    (line, col)
}

fn find_luacheck(custom_bin: Option<&str>) -> Option<PathBuf> {
    if let Some(bin) = custom_bin {
        let p = PathBuf::from(bin);
        if p.is_file() {
            return Some(p);
        }
        return find_in_path(bin);
    }
    find_in_path("luacheck")
}

fn find_in_path(name: &str) -> Option<PathBuf> {
    let path_var = std::env::var_os("PATH")?;
    let candidates: Vec<String> = if cfg!(windows) {
        let lower = name.to_ascii_lowercase();
        if lower.ends_with(".exe") || lower.ends_with(".bat") || lower.ends_with(".cmd") {
            vec![name.to_string()]
        } else {
            vec![
                format!("{}.exe", name),
                format!("{}.bat", name),
                format!("{}.cmd", name),
                name.to_string(),
            ]
        }
    } else {
        vec![name.to_string()]
    };

    for dir in std::env::split_paths(&path_var) {
        for cand in &candidates {
            let full = dir.join(cand);
            if full.is_file() {
                return Some(full);
            }
        }
    }
    None
}

fn run_luacheck(
    docs: &DocsIndex,
    code: &str,
    realm: &str,
    bin_path: &Path,
) -> Result<Vec<Diagnostic>, String> {
    let temp_dir = TempDir::new().map_err(|e| format!("Failed to create temp dir: {}", e))?;
    let lua_path = temp_dir.path().join("script.lua");
    let rc_path = temp_dir.path().join(".luacheckrc");

    std::fs::write(&lua_path, code)
        .map_err(|e| format!("Failed to write temp script.lua: {}", e))?;

    let globals = docs.globals_for_realm(realm);
    let rc_content = build_luacheckrc(&globals);
    std::fs::write(&rc_path, rc_content)
        .map_err(|e| format!("Failed to write temp .luacheckrc: {}", e))?;

    let output = invoke_luacheck(bin_path, &rc_path, &lua_path)?;
    let status_code = output.status.code().unwrap_or(3);
    if status_code >= 3 {
        let stderr = String::from_utf8_lossy(&output.stderr);
        let stdout = String::from_utf8_lossy(&output.stdout);
        return Err(format!(
            "luacheck failed with exit code {}: {}{}",
            status_code, stdout, stderr
        ));
    }

    let stdout = String::from_utf8_lossy(&output.stdout);
    Ok(parse_luacheck_plain(&stdout))
}

fn build_luacheckrc(globals: &[String]) -> String {
    let mut out = String::from("std = \"none\"\nunused_args = false\nread_globals = {\n");
    for g in globals {
        out.push_str(&format!("    \"{}\",\n", g));
    }
    out.push_str("}\n");
    out
}

fn invoke_luacheck(
    bin_path: &Path,
    rc_path: &Path,
    lua_path: &Path,
) -> Result<std::process::Output, String> {
    let rc_str = rc_path.to_string_lossy().to_string();
    let lua_str = lua_path.to_string_lossy().to_string();
    let bin_str = bin_path.to_string_lossy().to_string();

    let args = [
        "--formatter",
        "plain",
        "--codes",
        "--no-color",
        "--config",
        rc_str.as_str(),
        lua_str.as_str(),
    ];

    let is_batch = cfg!(windows)
        && matches!(
            bin_path
                .extension()
                .and_then(|e| e.to_str())
                .map(|s| s.to_ascii_lowercase())
                .as_deref(),
            Some("bat") | Some("cmd")
        );

    let output = if is_batch {
        Command::new("cmd")
            .arg("/C")
            .arg(&bin_str)
            .args(args)
            .output()
    } else {
        Command::new(bin_path).args(args).output()
    };

    output.map_err(|e| format!("Failed to execute luacheck ({}): {}", bin_str, e))
}

fn parse_luacheck_plain(stdout: &str) -> Vec<Diagnostic> {
    let mut diags = Vec::new();
    for line in stdout.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        if let Some(diag) = parse_plain_line(trimmed) {
            diags.push(diag);
        }
    }
    diags
}

fn parse_plain_line(line: &str) -> Option<Diagnostic> {
    let code_start_marker = line.find(": (")?;
    let before_code = &line[..code_start_marker];
    let after_marker = &line[code_start_marker + 3..];
    let close_paren = after_marker.find(") ")?;
    let code = after_marker[..close_paren].trim().to_string();
    let message = after_marker[close_paren + 2..].trim().to_string();

    let mut parts = before_code.rsplitn(3, ':');
    let col_str = parts.next()?;
    let line_str = parts.next()?;
    let line_num = line_str.trim().parse::<usize>().ok()?;
    let col_num = col_str.trim().parse::<usize>().ok()?;

    let severity = if code.starts_with('E') {
        "error"
    } else {
        "warning"
    };

    Some(Diagnostic {
        line: line_num,
        column: col_num,
        code,
        severity: severity.to_string(),
        message,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn directive_validation_catches_unknown_and_conflicting() {
        let docs = DocsIndex::from_embedded().unwrap();
        let code = "--@invalid_dir foo\n--@server\n--@client\nlocal x = 1\nprint(x)\n";
        let report = check_code(&docs, code, None).expect("check_code should succeed");
        assert!(!report.ok);
        assert!(report.diagnostics.iter().any(|d| d.code == "SF001"));
        assert!(report
            .diagnostics
            .iter()
            .any(|d| d.code == "SF002" && d.severity == "error"));
    }

    #[test]
    fn valid_starfallex_code_passes_luacheck() {
        let docs = DocsIndex::from_embedded().unwrap();
        let code = r#"--@name Test
--@client
local font = render.createFont("Roboto", 24, 400, true)
local me = owner()
hook.add("render", "draw_box", function()
    render.setFont(font)
    render.drawRect(0, 0, 100, 100)
    print(me:getPos())
end)
"#;
        let report = check_code(&docs, code, None).expect("check_code should succeed");
        assert!(
            report.ok,
            "expected ok=true, got diagnostics: {:?}",
            report.diagnostics
        );
        assert_eq!(report.error_count, 0);
        assert_eq!(report.warning_count, 0);
    }

    #[test]
    fn glua_globals_trigger_w113() {
        let docs = DocsIndex::from_embedded().unwrap();
        let code = "local p = LocalPlayer()\nents.Create(\"prop_physics\")\nprint(p)\n";
        let report = check_code(&docs, code, None).expect("check_code should succeed");
        assert!(!report.ok);
        assert!(report
            .diagnostics
            .iter()
            .any(|d| d.code == "W113" && d.message.contains("LocalPlayer")));
        assert!(report
            .diagnostics
            .iter()
            .any(|d| d.code == "W113" && d.message.contains("ents")));
    }

    #[test]
    fn syntax_error_triggers_e011() {
        let docs = DocsIndex::from_embedded().unwrap();
        let code = "local x = \n";
        let report = check_code(&docs, code, None).expect("check_code should succeed");
        assert!(!report.ok);
        assert!(report
            .diagnostics
            .iter()
            .any(|d| d.code == "E011" && d.severity == "error"));
    }

    #[test]
    fn catches_wrong_case_library_and_type_methods() {
        let docs = DocsIndex::from_embedded().unwrap();
        let code = r#"--@client
local me = owner()
render.DrawRect(0, 0, 50, 50)
print(me:GetPos())
"#;
        let report = check_code(&docs, code, None).unwrap();
        assert!(!report.ok);
        assert!(report
            .diagnostics
            .iter()
            .any(|d| d.code == "SF101" && d.message.contains("render.drawRect")));
        assert!(report
            .diagnostics
            .iter()
            .any(|d| d.code == "SF102" && d.message.contains(":getPos")));
    }

    #[test]
    fn catches_glua_hooks_and_realm_mismatch() {
        let docs = DocsIndex::from_embedded().unwrap();
        let code = r#"--@server
hook.add("HUDPaint", "bad_hook", function() end)
hook.add("drawhud", "wrong_realm_hook", function() end)
render.drawRect(0, 0, 10, 10)
"#;
        let report = check_code(&docs, code, None).unwrap();
        assert!(!report.ok);
        assert!(report
            .diagnostics
            .iter()
            .any(|d| d.code == "SF103" && d.message.contains("drawhud")));
        assert!(report.diagnostics.iter().any(|d| d.code == "SF104"));
        assert!(report.diagnostics.iter().any(|d| d.code == "SF105"));
    }

    #[test]
    fn catches_cpu_and_net_antipatterns() {
        let docs = DocsIndex::from_embedded().unwrap();
        let code = r#"--@shared
hook.add("render", "hot", function()
    local f = render.createFont("Roboto", 16)
    print(f)
end)
hook.add("think", "spam", function()
    net.start("sync_data")
    net.send()
end)
net.receive("SyncData", function() end)
"#;
        let report = check_code(&docs, code, None).unwrap();
        assert!(!report.ok);
        assert!(report.diagnostics.iter().any(|d| d.code == "SF201"));
        assert!(report.diagnostics.iter().any(|d| d.code == "SF301"));
        assert!(report.diagnostics.iter().any(|d| d.code == "SF303"));
    }

    #[test]
    fn missing_luacheck_degrades_gracefully_with_sf000() {
        let docs = DocsIndex::from_embedded().unwrap();
        let code = "--@client\nrender.DrawRect(0, 0, 10, 10)\n";
        let report = check_code_with_luacheck(
            &docs,
            code,
            None,
            Some("nonexistent_luacheck_xyz.bat"),
        )
        .expect("missing luacheck should degrade gracefully");
        assert!(!report.luacheck_available);
        assert!(!report.ok);
        assert!(report
            .diagnostics
            .iter()
            .any(|d| d.code == "SF000" && d.severity == "warning"));
        assert!(report.diagnostics.iter().any(|d| d.code == "SF101"));
    }
}
