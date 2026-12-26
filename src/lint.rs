use crate::docs::{DocsIndex, HookCheck, MemberCheck};
use full_moon::ast::{
    self, Ast, Block, Call, Expression, FunctionArgs, Index, Prefix, Suffix, Var, VarExpression,
};
use full_moon::tokenizer::{Position, StringLiteralQuoteType, Token, TokenReference, TokenType};
use full_moon::visitors::{Visit, Visitor};
use full_moon::LuaVersion;
use serde::Serialize;
use std::collections::HashSet;
use std::fmt::{self, Write as _};
use std::io;
use std::path::{Path, PathBuf};
use std::process::Command;
use tempfile::TempDir;

const HOT_HOOKS: &[&str] = &["think", "tick", "render", "drawhud", "renderoffscreen"];
const EXPENSIVE_HOOK_CALLS: &[(&str, &str)] = &[
    ("render", "createFont"),
    ("render", "createRenderTarget"),
    ("material", "create"),
    ("mesh", "createFromTable"),
];
const QUOTA_FUNCTIONS: &[&str] = &["quotaAverage", "quotaUsed", "quotaMax"];
const NET_GUARD_CALLS: &[(&str, &str)] = &[
    ("net", "getBytesLeft"),
    ("net", "getBitsLeft"),
    ("timer", "curtime"),
];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Realm {
    Shared,
    Server,
    Client,
}

impl Realm {
    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "shared" => Some(Self::Shared),
            "server" => Some(Self::Server),
            "client" => Some(Self::Client),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Shared => "shared",
            Self::Server => "server",
            Self::Client => "client",
        }
    }

    fn from_directives(has_server: bool, has_client: bool) -> Self {
        match (has_server, has_client) {
            (true, false) => Self::Server,
            (false, true) => Self::Client,
            (true, true) | (false, false) => Self::Shared,
        }
    }

    fn conflicts_with(self, other: Self) -> bool {
        matches!(
            (self, other),
            (Self::Server, Self::Client) | (Self::Client, Self::Server)
        )
    }
}

impl fmt::Display for Realm {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Severity {
    Error,
    Warning,
}

#[derive(Debug)]
pub enum LintError {
    InvalidRealm(String),
    TempDir(io::Error),
    TempWrite {
        file: &'static str,
        source: io::Error,
    },
    LuacheckExec {
        bin: PathBuf,
        source: io::Error,
    },
    LuacheckFailed {
        code: i32,
        stdout: String,
        stderr: String,
    },
}

impl fmt::Display for LintError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidRealm(realm) => write!(
                f,
                "Invalid realm '{}'. Expected one of: shared, server, client",
                realm
            ),
            Self::TempDir(source) => write!(f, "Failed to create temp dir: {}", source),
            Self::TempWrite { file, source } => {
                write!(f, "Failed to write temp {}: {}", file, source)
            }
            Self::LuacheckExec { bin, source } => {
                write!(
                    f,
                    "Failed to execute luacheck ({}): {}",
                    bin.display(),
                    source
                )
            }
            Self::LuacheckFailed {
                code,
                stdout,
                stderr,
            } => write!(
                f,
                "luacheck failed with exit code {}: {}{}",
                code, stdout, stderr
            ),
        }
    }
}

impl std::error::Error for LintError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::TempDir(source)
            | Self::TempWrite { source, .. }
            | Self::LuacheckExec { source, .. } => Some(source),
            Self::InvalidRealm(_) | Self::LuacheckFailed { .. } => None,
        }
    }
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct Diagnostic {
    pub line: usize,
    pub column: usize,
    pub code: String,
    pub severity: Severity,
    pub message: String,
}

impl Diagnostic {
    fn new(
        line: usize,
        column: usize,
        code: impl Into<String>,
        severity: Severity,
        message: impl Into<String>,
    ) -> Self {
        Self {
            line,
            column,
            code: code.into(),
            severity,
            message: message.into(),
        }
    }

    fn at_pos(
        pos: Position,
        code: impl Into<String>,
        severity: Severity,
        message: impl Into<String>,
    ) -> Self {
        Self::new(
            pos.line().max(1),
            pos.character().max(1),
            code,
            severity,
            message,
        )
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct LintReport {
    pub ok: bool,
    pub realm: Realm,
    pub luacheck_available: bool,
    pub error_count: usize,
    pub warning_count: usize,
    pub diagnostics: Vec<Diagnostic>,
}

pub fn check_code(
    docs: &DocsIndex,
    code: &str,
    realm_override: Option<&str>,
) -> Result<LintReport, LintError> {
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
) -> Result<LintReport, LintError> {
    let ast_result = full_moon::parse_fallible(code, LuaVersion::luajit());
    let ast = ast_result.ast();

    let known_directives = docs.directive_names();
    let directives = analyze_directives(ast, code, &known_directives);
    let realm = resolve_realm(realm_override, &directives)?;

    let mut diagnostics = directives.diagnostics;
    diagnostics.extend(run_starfall_static_checks(docs, ast, realm));

    let (luacheck_available, external_diags) = run_external_checks(
        docs,
        code,
        realm,
        luacheck_bin_override,
        ast_result.errors(),
    )?;
    diagnostics.extend(external_diags);

    diagnostics.sort_by_key(|d| (d.line, d.column));
    let (error_count, warning_count) = count_severities(&diagnostics);

    Ok(LintReport {
        ok: error_count == 0 && warning_count == 0,
        realm,
        luacheck_available,
        error_count,
        warning_count,
        diagnostics,
    })
}

fn count_severities(diagnostics: &[Diagnostic]) -> (usize, usize) {
    diagnostics
        .iter()
        .fold((0, 0), |(errors, warnings), diag| match diag.severity {
            Severity::Error => (errors + 1, warnings),
            Severity::Warning => (errors, warnings + 1),
        })
}

struct DirectiveReport {
    has_server: bool,
    has_client: bool,
    diagnostics: Vec<Diagnostic>,
}

fn resolve_realm(
    realm_override: Option<&str>,
    directives: &DirectiveReport,
) -> Result<Realm, LintError> {
    let explicit = realm_override.map(str::trim).filter(|s| !s.is_empty());
    match explicit {
        Some(raw) => {
            Realm::parse(raw).ok_or_else(|| LintError::InvalidRealm(raw.to_ascii_lowercase()))
        }
        None => Ok(Realm::from_directives(
            directives.has_server,
            directives.has_client,
        )),
    }
}

fn analyze_directives(
    ast: &Ast,
    source: &str,
    known_directives: &HashSet<String>,
) -> DirectiveReport {
    let mut visitor = DirectiveVisitor {
        source,
        known_directives,
        has_server: false,
        has_client: false,
        diagnostics: Vec::new(),
    };
    visitor.visit_ast(ast);

    if visitor.has_server && visitor.has_client {
        visitor.diagnostics.push(Diagnostic::new(
            1,
            1,
            "SF002",
            Severity::Error,
            "Conflicting realm directives: both '--@server' and '--@client' are present",
        ));
    }

    DirectiveReport {
        has_server: visitor.has_server,
        has_client: visitor.has_client,
        diagnostics: visitor.diagnostics,
    }
}

struct DirectiveVisitor<'a> {
    source: &'a str,
    known_directives: &'a HashSet<String>,
    has_server: bool,
    has_client: bool,
    diagnostics: Vec<Diagnostic>,
}

impl Visitor for DirectiveVisitor<'_> {
    fn visit_single_line_comment(&mut self, token: &Token) {
        let TokenType::SingleLineComment { comment } = token.token_type() else {
            return;
        };
        let pos = token.start_position();
        if !is_only_whitespace_before_on_line(self.source, pos) {
            return;
        }
        let Some(rest) = comment.strip_prefix('@') else {
            return;
        };
        let dir_name: String = rest
            .chars()
            .take_while(|c| c.is_ascii_alphanumeric() || *c == '_')
            .collect();
        if dir_name.is_empty() {
            return;
        }

        let lower = dir_name.to_ascii_lowercase();
        match lower.as_str() {
            "server" => self.has_server = true,
            "client" => self.has_client = true,
            _ => {}
        }

        if !self.known_directives.contains(&lower) {
            self.diagnostics.push(Diagnostic::at_pos(
                pos,
                "SF001",
                Severity::Warning,
                format!("Unknown StarfallEx directive '--@{}'", dir_name),
            ));
        }
    }
}

fn is_only_whitespace_before_on_line(source: &str, pos: Position) -> bool {
    let end = pos.bytes().min(source.len());
    let prefix = &source.as_bytes()[..end];
    let line_start = prefix
        .iter()
        .rposition(|&b| b == b'\n')
        .map_or(0, |idx| idx + 1);
    prefix[line_start..]
        .iter()
        .all(|&b| matches!(b, b' ' | b'\t' | b'\r'))
}

fn run_external_checks(
    docs: &DocsIndex,
    code: &str,
    realm: Realm,
    luacheck_bin_override: Option<&str>,
    parse_errors: &[full_moon::Error],
) -> Result<(bool, Vec<Diagnostic>), LintError> {
    let Some(bin_path) = find_luacheck(luacheck_bin_override) else {
        let mut diagnostics = Vec::with_capacity(parse_errors.len() + 1);
        diagnostics.push(Diagnostic::new(
            1,
            1,
            "SF000",
            Severity::Warning,
            "luacheck is not installed or not found on PATH; globals check was skipped (full_moon syntax parsing and StarfallEx static checks still ran). Install via: luarocks install luacheck",
        ));
        diagnostics.extend(parse_errors.iter().map(|err| {
            let (start, _) = err.range();
            Diagnostic::at_pos(
                start,
                "SF003",
                Severity::Error,
                err.error_message().into_owned(),
            )
        }));
        return Ok((false, diagnostics));
    };

    let diagnostics = run_luacheck(docs, code, realm, &bin_path)?;
    Ok((true, diagnostics))
}

fn run_starfall_static_checks(docs: &DocsIndex, ast: &Ast, realm: Realm) -> Vec<Diagnostic> {
    let mut visitor = StarfallLintVisitor {
        docs,
        realm,
        scopes: LexicalScopes::root(),
        diagnostics: Vec::new(),
        has_quota_check: false,
        zero_timers: Vec::new(),
        net: NetProtocolState::default(),
    };
    visitor.visit_ast(ast);
    visitor.finish()
}

struct LexicalScopes<'a> {
    outer: Option<&'a LexicalScopes<'a>>,
    frames: Vec<HashSet<String>>,
}

impl<'a> LexicalScopes<'a> {
    fn root() -> Self {
        Self {
            outer: None,
            frames: Vec::new(),
        }
    }

    fn child(outer: &'a LexicalScopes<'a>) -> Self {
        Self {
            outer: Some(outer),
            frames: Vec::new(),
        }
    }

    fn push_frame(&mut self) {
        self.frames.push(HashSet::new());
    }

    fn pop_frame(&mut self) {
        self.frames.pop();
    }

    fn push_params(&mut self, body: &ast::FunctionBody) {
        let params = body
            .parameters()
            .iter()
            .filter_map(|param| match param {
                ast::Parameter::Name(tok) => ident_name(tok).map(str::to_string),
                _ => None,
            })
            .collect();
        self.frames.push(params);
    }

    fn declare(&mut self, name: &str) {
        if let Some(frame) = self.frames.last_mut() {
            frame.insert(name.to_string());
        }
    }

    fn declare_assignment(&mut self, assignment: &ast::LocalAssignment) {
        for name_tok in assignment.names() {
            if let Some(name) = ident_name(name_tok) {
                self.declare(name);
            }
        }
    }

    fn is_shadowed(&self, name: &str) -> bool {
        self.frames.iter().any(|frame| frame.contains(name))
            || self.outer.is_some_and(|outer| outer.is_shadowed(name))
    }
}

#[derive(Default)]
struct NetProtocolState {
    first_start: Option<Position>,
    has_send: bool,
    first_write: Option<Position>,
    sent_messages: Vec<(String, Position)>,
    received_messages: HashSet<String>,
}

impl NetProtocolState {
    fn record_member(&mut self, member: &str, pos: Position) {
        if member == "start" {
            self.first_start.get_or_insert(pos);
        } else if member == "send" {
            self.has_send = true;
        } else if member.starts_with("write") {
            self.first_write.get_or_insert(pos);
        }
    }

    fn record_call(&mut self, member: &str, pos: Position, args: Option<&FunctionArgs>) {
        self.record_member(member, pos);
        let Some(args) = args else { return };
        let Some((msg_name, arg_pos)) = first_string_arg(args) else {
            return;
        };
        match member {
            "start" => self.sent_messages.push((msg_name, arg_pos)),
            "receive" => {
                self.received_messages.insert(msg_name);
            }
            _ => {}
        }
    }

    fn into_diagnostics(self, realm: Realm) -> Vec<Diagnostic> {
        let mut diagnostics = Vec::new();

        if let Some(pos) = self.first_start {
            if !self.has_send {
                diagnostics.push(Diagnostic::at_pos(
                    pos,
                    "SF302",
                    Severity::Warning,
                    "'net.start()' is called without a corresponding 'net.send()'",
                ));
            }
        } else if let Some(pos) = self.first_write {
            diagnostics.push(Diagnostic::at_pos(
                pos,
                "SF302",
                Severity::Warning,
                "'net.write*' is called without 'net.start()'",
            ));
        }

        if realm == Realm::Shared
            && !self.sent_messages.is_empty()
            && !self.received_messages.is_empty()
        {
            for (msg_name, pos) in self.sent_messages {
                if !self.received_messages.contains(&msg_name) {
                    diagnostics.push(Diagnostic::at_pos(
                        pos,
                        "SF303",
                        Severity::Warning,
                        format!(
                            "'net.start(\"{}\")' has no matching 'net.receive(\"{}\", ...)' in this shared script",
                            msg_name, msg_name
                        ),
                    ));
                }
            }
        }

        diagnostics
    }
}

struct LibMember<'a> {
    lib: &'a str,
    member: &'a str,
    pos: Position,
}

struct StarfallLintVisitor<'a> {
    docs: &'a DocsIndex,
    realm: Realm,
    scopes: LexicalScopes<'static>,
    diagnostics: Vec<Diagnostic>,
    has_quota_check: bool,
    zero_timers: Vec<Position>,
    net: NetProtocolState,
}

impl StarfallLintVisitor<'_> {
    fn check_lib_member(&mut self, access: &LibMember<'_>) {
        if self.scopes.is_shadowed(access.lib) {
            return;
        }
        match self.docs.library_member_check(access.lib, access.member) {
            MemberCheck::NotALibrary => {}
            MemberCheck::WrongCase { suggestion, .. } => {
                self.diagnostics.push(Diagnostic::at_pos(
                    access.pos,
                    "SF101",
                    Severity::Error,
                    format!(
                        "Unknown StarfallEx function/field '{}.{}' (did you mean '{}.{}'?)",
                        access.lib, access.member, access.lib, suggestion
                    ),
                ));
            }
            MemberCheck::Unknown => {
                self.diagnostics.push(Diagnostic::at_pos(
                    access.pos,
                    "SF101",
                    Severity::Error,
                    format!(
                        "Unknown StarfallEx library member '{}.{}'",
                        access.lib, access.member
                    ),
                ));
            }
            MemberCheck::Found { realm } => {
                let item_realm = Realm::parse(&realm).unwrap_or(Realm::Shared);
                if self.realm.conflicts_with(item_realm) {
                    self.diagnostics.push(Diagnostic::at_pos(
                        access.pos,
                        "SF105",
                        Severity::Error,
                        format!(
                            "'{}.{}' is {}-only and cannot be used in a '--@{}' script",
                            access.lib, access.member, item_realm, self.realm
                        ),
                    ));
                }
            }
        }
    }

    fn check_quota_reference(&mut self, tok: &TokenReference) {
        if let Some(name) = ident_name(tok) {
            if !self.scopes.is_shadowed(name) && QUOTA_FUNCTIONS.contains(&name) {
                self.has_quota_check = true;
            }
        }
    }

    fn check_hook_add(&mut self, args: &FunctionArgs) {
        let Some((hook_name, arg_pos)) = first_string_arg(args) else {
            return;
        };

        self.check_hook_name(&hook_name, arg_pos);

        let lower_hook = hook_name.to_ascii_lowercase();
        if HOT_HOOKS.contains(&lower_hook.as_str()) {
            if let Some(Expression::Function(callback)) = nth_call_arg(args, 2) {
                self.check_hot_hook_body(&hook_name, callback.body());
            }
        }
    }

    fn check_hook_name(&mut self, hook_name: &str, arg_pos: Position) {
        match self.docs.hook_check(hook_name) {
            HookCheck::GluaAlias { suggestion } => {
                self.diagnostics.push(Diagnostic::at_pos(
                    arg_pos,
                    "SF103",
                    Severity::Error,
                    format!(
                        "GLua hook '{}' does not exist in StarfallEx (did you mean '{}'?)",
                        hook_name, suggestion
                    ),
                ));
            }
            HookCheck::Found { realm } => {
                let hook_realm = Realm::parse(&realm).unwrap_or(Realm::Shared);
                if self.realm.conflicts_with(hook_realm) {
                    self.diagnostics.push(Diagnostic::at_pos(
                        arg_pos,
                        "SF104",
                        Severity::Error,
                        format!(
                            "Hook '{}' is {}-only and cannot be used in a '--@{}' script",
                            hook_name, hook_realm, self.realm
                        ),
                    ));
                }
            }
            HookCheck::Unknown => {}
        }
    }

    fn check_hot_hook_body(&mut self, hook_name: &str, body: &ast::FunctionBody) {
        let mut hot = HotHookVisitor {
            scopes: LexicalScopes::child(&self.scopes),
            expensive_calls: Vec::new(),
            net_starts: Vec::new(),
            has_net_guard: false,
        };
        // Visit the full FunctionBody so callback parameters shadow outer libraries.
        body.visit(&mut hot);

        for (lib, member, pos) in hot.expensive_calls {
            self.diagnostics.push(Diagnostic::at_pos(
                pos,
                "SF201",
                Severity::Warning,
                format!(
                    "Expensive resource creation '{}.{}' inside hot hook '{}'; create it once outside the hook to avoid CPU/resource limits",
                    lib, member, hook_name
                ),
            ));
        }

        if !hot.has_net_guard {
            for pos in hot.net_starts {
                self.diagnostics.push(Diagnostic::at_pos(
                    pos,
                    "SF301",
                    Severity::Warning,
                    format!(
                        "Calling 'net.start' inside hot hook '{}' without 'net.getBytesLeft()' or rate-limiting can exceed StarfallEx net limits",
                        hook_name
                    ),
                ));
            }
        }
    }

    fn check_timer_create(&mut self, pos: Position, args: &FunctionArgs) {
        if let (Some(delay), Some(reps)) = (nth_call_arg(args, 1), nth_call_arg(args, 2)) {
            if is_zero_number_expr(delay) && is_zero_number_expr(reps) {
                self.zero_timers.push(pos);
            }
        }
    }

    fn finish(mut self) -> Vec<Diagnostic> {
        if !self.has_quota_check {
            for pos in self.zero_timers {
                self.diagnostics.push(Diagnostic::at_pos(
                    pos,
                    "SF202",
                    Severity::Warning,
                    "0-second repeating timer detected without CPU quota check ('quotaAverage()' / 'quotaUsed()')",
                ));
            }
        }
        self.diagnostics
            .extend(self.net.into_diagnostics(self.realm));
        self.diagnostics
    }
}

impl Visitor for StarfallLintVisitor<'_> {
    fn visit_block(&mut self, _node: &Block) {
        self.scopes.push_frame();
    }

    fn visit_block_end(&mut self, _node: &Block) {
        self.scopes.pop_frame();
    }

    fn visit_function_body(&mut self, node: &ast::FunctionBody) {
        self.scopes.push_params(node);
    }

    fn visit_function_body_end(&mut self, _node: &ast::FunctionBody) {
        self.scopes.pop_frame();
    }

    fn visit_local_function(&mut self, node: &ast::LocalFunction) {
        if let Some(name) = ident_name(node.name()) {
            self.scopes.declare(name);
        }
    }

    fn visit_local_assignment_end(&mut self, node: &ast::LocalAssignment) {
        self.scopes.declare_assignment(node);
    }

    fn visit_var(&mut self, node: &Var) {
        if let Var::Name(tok) = node {
            self.check_quota_reference(tok);
        }
    }

    fn visit_var_expression(&mut self, node: &VarExpression) {
        let Some(access) = extract_lib_member(node.prefix(), node.suffixes()) else {
            return;
        };
        self.check_lib_member(&access);
        if !self.scopes.is_shadowed(access.lib) && access.lib == "net" {
            self.net.record_member(access.member, access.pos);
        }
    }

    fn visit_function_call(&mut self, node: &ast::FunctionCall) {
        if let Prefix::Name(tok) = node.prefix() {
            self.check_quota_reference(tok);
        }

        let Some((access, call_args)) = extract_lib_member_call(node.prefix(), node.suffixes())
        else {
            return;
        };
        self.check_lib_member(&access);

        if self.scopes.is_shadowed(access.lib) {
            return;
        }

        match (access.lib, access.member, call_args) {
            ("hook", "add", Some(args)) => self.check_hook_add(args),
            ("timer", "create", Some(args)) => self.check_timer_create(access.pos, args),
            ("net", member, args) => self.net.record_call(member, access.pos, args),
            _ => {}
        }
    }

    fn visit_method_call(&mut self, node: &ast::MethodCall) {
        let name_tok = node.name();
        let Some(method) = ident_name(name_tok) else {
            return;
        };
        if let Some(suggestion) = self.docs.type_method_case_suggestion(method) {
            self.diagnostics.push(Diagnostic::at_pos(
                name_tok.token().start_position(),
                "SF102",
                Severity::Error,
                format!(
                    "Invalid StarfallEx method casing ':{}' (did you mean ':{}'?)",
                    method, suggestion
                ),
            ));
        }
    }
}

struct HotHookVisitor<'a> {
    scopes: LexicalScopes<'a>,
    expensive_calls: Vec<(&'static str, &'static str, Position)>,
    net_starts: Vec<Position>,
    has_net_guard: bool,
}

impl HotHookVisitor<'_> {
    fn record_access(&mut self, access: &LibMember<'_>) {
        if self.scopes.is_shadowed(access.lib) {
            return;
        }
        if let Some(&(lib, member)) = EXPENSIVE_HOOK_CALLS
            .iter()
            .find(|&&(l, m)| l == access.lib && m == access.member)
        {
            self.expensive_calls.push((lib, member, access.pos));
        }
        if access.lib == "net" && access.member == "start" {
            self.net_starts.push(access.pos);
        }
        if NET_GUARD_CALLS
            .iter()
            .any(|&(l, m)| l == access.lib && m == access.member)
        {
            self.has_net_guard = true;
        }
    }
}

impl Visitor for HotHookVisitor<'_> {
    fn visit_block(&mut self, _node: &Block) {
        self.scopes.push_frame();
    }

    fn visit_block_end(&mut self, _node: &Block) {
        self.scopes.pop_frame();
    }

    fn visit_function_body(&mut self, node: &ast::FunctionBody) {
        self.scopes.push_params(node);
    }

    fn visit_function_body_end(&mut self, _node: &ast::FunctionBody) {
        self.scopes.pop_frame();
    }

    fn visit_local_function(&mut self, node: &ast::LocalFunction) {
        if let Some(name) = ident_name(node.name()) {
            self.scopes.declare(name);
        }
    }

    fn visit_local_assignment_end(&mut self, node: &ast::LocalAssignment) {
        self.scopes.declare_assignment(node);
    }

    fn visit_var_expression(&mut self, node: &VarExpression) {
        if let Some(access) = extract_lib_member(node.prefix(), node.suffixes()) {
            self.record_access(&access);
        }
    }

    fn visit_function_call(&mut self, node: &ast::FunctionCall) {
        if let Some(access) = extract_lib_member(node.prefix(), node.suffixes()) {
            self.record_access(&access);
        }
    }
}

fn ident_name(tok: &TokenReference) -> Option<&str> {
    match tok.token().token_type() {
        TokenType::Identifier { identifier } => Some(identifier.as_str()),
        _ => None,
    }
}

fn extract_lib_member<'a>(
    prefix: &'a Prefix,
    mut suffixes: impl Iterator<Item = &'a Suffix>,
) -> Option<LibMember<'a>> {
    let Prefix::Name(prefix_tok) = prefix else {
        return None;
    };
    let lib = ident_name(prefix_tok)?;
    let Some(Suffix::Index(Index::Dot {
        name: member_tok, ..
    })) = suffixes.next()
    else {
        return None;
    };
    let member = ident_name(member_tok)?;
    Some(LibMember {
        lib,
        member,
        pos: prefix_tok.token().start_position(),
    })
}

fn extract_lib_member_call<'a>(
    prefix: &'a Prefix,
    mut suffixes: impl Iterator<Item = &'a Suffix>,
) -> Option<(LibMember<'a>, Option<&'a FunctionArgs>)> {
    let access = extract_lib_member(prefix, suffixes.by_ref())?;
    let call_args = match suffixes.next() {
        Some(Suffix::Call(Call::AnonymousCall(args))) => Some(args.as_ref()),
        _ => None,
    };
    Some((access, call_args))
}

fn nth_call_arg(args: &FunctionArgs, index: usize) -> Option<&Expression> {
    match args {
        FunctionArgs::Parentheses { arguments, .. } => arguments.iter().nth(index),
        _ => None,
    }
}

fn first_string_arg(args: &FunctionArgs) -> Option<(String, Position)> {
    match args {
        FunctionArgs::Parentheses { arguments, .. } => {
            decode_lua_string_expr(arguments.iter().next()?)
        }
        FunctionArgs::String(tok) => decode_lua_string_token_ref(tok),
        _ => None,
    }
}

fn decode_lua_string_expr(expr: &Expression) -> Option<(String, Position)> {
    match expr {
        Expression::String(tok) => decode_lua_string_token_ref(tok),
        Expression::Parentheses { expression, .. } => decode_lua_string_expr(expression),
        _ => None,
    }
}

fn decode_lua_string_token_ref(tok: &TokenReference) -> Option<(String, Position)> {
    let TokenType::StringLiteral {
        literal,
        quote_type,
        ..
    } = tok.token().token_type()
    else {
        return None;
    };

    let decoded = match quote_type {
        StringLiteralQuoteType::Brackets => literal
            .as_str()
            .strip_prefix("\r\n")
            .or_else(|| literal.as_str().strip_prefix('\n'))
            .unwrap_or(literal.as_str())
            .to_string(),
        _ => unescape_lua_quoted_string(literal.as_str()),
    };

    Some((decoded, tok.token().start_position()))
}

fn unescape_lua_quoted_string(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut chars = raw.chars().peekable();

    while let Some(ch) = chars.next() {
        if ch == '\\' {
            decode_escape(&mut chars, &mut out);
        } else {
            out.push(ch);
        }
    }

    out
}

fn decode_escape(chars: &mut std::iter::Peekable<std::str::Chars<'_>>, out: &mut String) {
    let Some(esc) = chars.next() else { return };
    match esc {
        'a' => out.push('\x07'),
        'b' => out.push('\x08'),
        'f' => out.push('\x0c'),
        'n' => out.push('\n'),
        'r' => out.push('\r'),
        't' => out.push('\t'),
        'v' => out.push('\x0b'),
        '\\' => out.push('\\'),
        '"' => out.push('"'),
        '\'' => out.push('\''),
        '\n' => out.push('\n'),
        '\r' => {
            chars.next_if_eq(&'\n');
            out.push('\n');
        }
        'x' => decode_hex_escape(chars, out),
        d if d.is_ascii_digit() => decode_decimal_escape(d, chars, out),
        other => out.push(other),
    }
}

fn decode_hex_escape(chars: &mut std::iter::Peekable<std::str::Chars<'_>>, out: &mut String) {
    let mut hex = String::with_capacity(2);
    for _ in 0..2 {
        if let Some(ch) = chars.next_if(char::is_ascii_hexdigit) {
            hex.push(ch);
        } else {
            break;
        }
    }
    if hex.len() == 2 {
        if let Ok(byte) = u8::from_str_radix(&hex, 16) {
            out.push(byte as char);
            return;
        }
    }
    out.push('x');
    out.push_str(&hex);
}

fn decode_decimal_escape(
    first: char,
    chars: &mut std::iter::Peekable<std::str::Chars<'_>>,
    out: &mut String,
) {
    let mut digits = String::with_capacity(3);
    digits.push(first);
    for _ in 0..2 {
        if let Some(ch) = chars.next_if(char::is_ascii_digit) {
            digits.push(ch);
        } else {
            break;
        }
    }
    if let Ok(val) = digits.parse::<u16>() {
        if val <= u8::MAX as u16 {
            out.push((val as u8) as char);
            return;
        }
    }
    out.push_str(&digits);
}

fn is_zero_number_expr(expr: &Expression) -> bool {
    match expr {
        Expression::Number(tok) => matches!(
            tok.token().token_type(),
            TokenType::Number { text } if is_lua_zero_literal(text.as_str())
        ),
        Expression::Parentheses { expression, .. } => is_zero_number_expr(expression),
        Expression::UnaryOperator { unop, expression } => {
            matches!(unop, ast::UnOp::Minus(_)) && is_zero_number_expr(expression)
        }
        _ => false,
    }
}

fn is_lua_zero_literal(raw: &str) -> bool {
    let trimmed = raw
        .trim_end_matches(['u', 'U', 'l', 'L', 'i', 'I'])
        .replace('_', "");
    let mantissa = if let Some(hex) = trimmed
        .strip_prefix("0x")
        .or_else(|| trimmed.strip_prefix("0X"))
    {
        hex.split_once(['p', 'P']).map_or(hex, |(m, _)| m)
    } else {
        trimmed
            .split_once(['e', 'E'])
            .map_or(trimmed.as_str(), |(m, _)| m)
    };
    !mantissa.is_empty() && mantissa.contains('0') && mantissa.chars().all(|c| c == '0' || c == '.')
}

fn find_luacheck(custom_bin: Option<&str>) -> Option<PathBuf> {
    if let Some(bin) = custom_bin {
        let path = PathBuf::from(bin);
        if path.is_file() {
            return Some(path);
        }
        return find_in_path(bin);
    }
    find_in_path("luacheck")
}

fn has_windows_exec_ext(path: &Path) -> bool {
    matches!(
        path.extension()
            .and_then(|e| e.to_str())
            .map(str::to_ascii_lowercase)
            .as_deref(),
        Some("exe" | "bat" | "cmd")
    )
}

fn is_windows_batch_file(path: &Path) -> bool {
    cfg!(windows)
        && matches!(
            path.extension()
                .and_then(|e| e.to_str())
                .map(str::to_ascii_lowercase)
                .as_deref(),
            Some("bat" | "cmd")
        )
}

fn find_in_path(name: &str) -> Option<PathBuf> {
    let path_var = std::env::var_os("PATH")?;
    let candidates = if cfg!(windows) && !has_windows_exec_ext(Path::new(name)) {
        vec![
            format!("{}.exe", name),
            format!("{}.bat", name),
            format!("{}.cmd", name),
            name.to_string(),
        ]
    } else {
        vec![name.to_string()]
    };

    std::env::split_paths(&path_var).find_map(|dir| {
        candidates
            .iter()
            .map(|cand| dir.join(cand))
            .find(|full| full.is_file())
    })
}

fn run_luacheck(
    docs: &DocsIndex,
    code: &str,
    realm: Realm,
    bin_path: &Path,
) -> Result<Vec<Diagnostic>, LintError> {
    let temp_dir = TempDir::new().map_err(LintError::TempDir)?;
    let lua_path = temp_dir.path().join("script.lua");
    let rc_path = temp_dir.path().join(".luacheckrc");

    std::fs::write(&lua_path, code).map_err(|source| LintError::TempWrite {
        file: "script.lua",
        source,
    })?;

    let rc_content = build_luacheckrc(&docs.globals_for_realm(realm.as_str()));
    std::fs::write(&rc_path, rc_content).map_err(|source| LintError::TempWrite {
        file: ".luacheckrc",
        source,
    })?;

    let output = invoke_luacheck(bin_path, &rc_path, &lua_path)?;
    let status_code = output.status.code().unwrap_or(3);
    if status_code >= 3 {
        return Err(LintError::LuacheckFailed {
            code: status_code,
            stdout: String::from_utf8_lossy(&output.stdout).into_owned(),
            stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
        });
    }

    Ok(parse_luacheck_plain(&String::from_utf8_lossy(
        &output.stdout,
    )))
}

fn build_luacheckrc(globals: &[String]) -> String {
    let mut out = String::from("std = \"none\"\nunused_args = false\nread_globals = {\n");
    for global in globals {
        let _ = writeln!(out, "    \"{}\",", global);
    }
    out.push_str("}\n");
    out
}

fn invoke_luacheck(
    bin_path: &Path,
    rc_path: &Path,
    lua_path: &Path,
) -> Result<std::process::Output, LintError> {
    let mut cmd = if is_windows_batch_file(bin_path) {
        let mut cmd = Command::new("cmd");
        cmd.arg("/C").arg(bin_path);
        cmd
    } else {
        Command::new(bin_path)
    };

    cmd.args(["--formatter", "plain", "--codes", "--no-color", "--config"])
        .arg(rc_path)
        .arg(lua_path)
        .output()
        .map_err(|source| LintError::LuacheckExec {
            bin: bin_path.to_path_buf(),
            source,
        })
}

fn parse_luacheck_plain(stdout: &str) -> Vec<Diagnostic> {
    stdout
        .lines()
        .filter_map(|line| parse_plain_line(line.trim()))
        .collect()
}

fn parse_plain_line(line: &str) -> Option<Diagnostic> {
    let (before_code, after_marker) = line.split_once(": (")?;
    let (raw_code, raw_message) = after_marker.split_once(") ")?;
    let (before_col, col_str) = before_code.rsplit_once(':')?;
    let (_, line_str) = before_col.rsplit_once(':')?;

    let line_num = line_str.trim().parse::<usize>().ok()?;
    let col_num = col_str.trim().parse::<usize>().ok()?;
    let code = raw_code.trim();
    let severity = if code.starts_with('E') {
        Severity::Error
    } else {
        Severity::Warning
    };

    Some(Diagnostic::new(
        line_num,
        col_num,
        code,
        severity,
        raw_message.trim(),
    ))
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
            .any(|d| d.code == "SF002" && d.severity == Severity::Error));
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
            .any(|d| d.code == "E011" && d.severity == Severity::Error));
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
        let report =
            check_code_with_luacheck(&docs, code, None, Some("nonexistent_luacheck_xyz.bat"))
                .expect("missing luacheck should degrade gracefully");
        assert!(!report.luacheck_available);
        assert!(!report.ok);
        assert!(report
            .diagnostics
            .iter()
            .any(|d| d.code == "SF000" && d.severity == Severity::Warning));
        assert!(report.diagnostics.iter().any(|d| d.code == "SF101"));
    }

    #[test]
    fn missing_luacheck_still_reports_full_moon_syntax_errors() {
        let docs = DocsIndex::from_embedded().unwrap();
        let code = "local x = \n";
        let report =
            check_code_with_luacheck(&docs, code, None, Some("nonexistent_luacheck_xyz.bat"))
                .expect("missing luacheck should degrade gracefully");
        assert!(!report.luacheck_available);
        assert!(!report.ok);
        assert!(report
            .diagnostics
            .iter()
            .any(|d| d.code == "SF000" && d.severity == Severity::Warning));
        assert!(report
            .diagnostics
            .iter()
            .any(|d| d.code == "SF003" && d.severity == Severity::Error));
    }

    #[test]
    fn ast_ignores_directives_and_calls_inside_strings_and_comments() {
        let docs = DocsIndex::from_embedded().unwrap();
        let code = r#"--@name Safe
--@client
local s = [[
--@server
--@unknown_directive
render.DrawRect(0, 0, 10, 10)
hook.add("HUDPaint", "fake", function() end)
]]
-- render.BadCall()
print(s)
"#;
        let report = check_code(&docs, code, None).unwrap();
        assert!(
            report.ok,
            "expected ok=true, got diagnostics: {:?}",
            report.diagnostics
        );
    }

    #[test]
    fn ast_handles_shadowed_locals_sugar_calls_and_multiline_timer() {
        let docs = DocsIndex::from_embedded().unwrap();
        let code = r#"--@shared
local function helper(render)
    render.customMethod()
end
helper({})
timer.create(
    "spin",
    0.0,
    0,
    function()
        print("tick")
    end
)
net.start [[sync_a]]
net.send()
net.receive("sync_b", function() end)
local me = owner()
me:GetPos "arg"
"#;
        let report = check_code(&docs, code, None).unwrap();
        assert!(!report.ok);
        assert!(
            !report
                .diagnostics
                .iter()
                .any(|d| d.code == "SF101" && d.message.contains("customMethod")),
            "shadowed local 'render' should not trigger SF101: {:?}",
            report.diagnostics
        );
        assert!(report.diagnostics.iter().any(|d| d.code == "SF202"));
        assert!(report
            .diagnostics
            .iter()
            .any(|d| d.code == "SF303" && d.message.contains("sync_a")));
        assert!(report
            .diagnostics
            .iter()
            .any(|d| d.code == "SF102" && d.message.contains(":getPos")));
    }

    #[test]
    fn ast_handles_luajit_syntax_and_zero_timer_with_quota_guard() {
        let docs = DocsIndex::from_embedded().unwrap();
        let code = r#"--@server
local x = 1LL
print(x)
timer.create("guarded", 0, 0, function()
    if quotaAverage() > 0.5 then return end
    goto skip
    ::skip::
end)
"#;
        let report = check_code(&docs, code, None).unwrap();
        assert!(
            !report.diagnostics.iter().any(|d| d.code == "SF202"),
            "quotaAverage() should suppress SF202: {:?}",
            report.diagnostics
        );
        assert!(
            !report.diagnostics.iter().any(|d| d.code == "SF003"),
            "LuaJIT syntax should parse cleanly: {:?}",
            report.diagnostics
        );
    }

    #[test]
    fn ast_hot_hook_respects_callback_params_and_ignores_guard_in_string() {
        let docs = DocsIndex::from_embedded().unwrap();
        let code = r#"--@client
hook.add("render", "shadowed", function(render)
    render.createFont("Roboto", 16)
end)
hook.add("think", "spam", function()
    local note = "net.getBytesLeft()"
    print(note)
    net.start("ping")
    net.send()
end)
"#;
        let report = check_code(&docs, code, None).unwrap();
        assert!(
            !report.diagnostics.iter().any(|d| d.code == "SF201"),
            "callback parameter 'render' should shadow outer library: {:?}",
            report.diagnostics
        );
        assert!(
            report.diagnostics.iter().any(|d| d.code == "SF301"),
            "string containing net.getBytesLeft() must not suppress SF301: {:?}",
            report.diagnostics
        );
    }

    #[test]
    fn invalid_realm_returns_typed_error_and_json_preserves_lowercase_enums() {
        let docs = DocsIndex::from_embedded().unwrap();
        let err = check_code_with_luacheck(&docs, "", Some("menu"), Some("missing.bat"))
            .expect_err("invalid realm must fail");
        assert!(matches!(err, LintError::InvalidRealm(ref r) if r == "menu"));

        let report = check_code_with_luacheck(
            &docs,
            "--@client\nrender.DrawRect(0, 0, 1, 1)\n",
            None,
            Some("missing.bat"),
        )
        .unwrap();
        let json = serde_json::to_value(&report).unwrap();
        assert_eq!(json["realm"], "client");
        assert!(json["diagnostics"]
            .as_array()
            .unwrap()
            .iter()
            .any(|d| d["code"] == "SF101" && d["severity"] == "error"));
        assert!(json["diagnostics"]
            .as_array()
            .unwrap()
            .iter()
            .any(|d| d["code"] == "SF000" && d["severity"] == "warning"));
    }

    #[test]
    fn parse_plain_line_handles_windows_drive_prefix() {
        let diag = parse_plain_line(
            r"C:\Temp\script.lua:12:5: (W113) accessing undefined global 'LocalPlayer'",
        )
        .expect("valid luacheck line");
        assert_eq!(diag.line, 12);
        assert_eq!(diag.column, 5);
        assert_eq!(diag.code, "W113");
        assert_eq!(diag.severity, Severity::Warning);
        assert_eq!(diag.message, "accessing undefined global 'LocalPlayer'");
    }
}
