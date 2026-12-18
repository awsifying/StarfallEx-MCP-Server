use serde::de::{self, Deserializer, MapAccess, SeqAccess, Visitor};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::fmt;
use std::marker::PhantomData;
use std::path::Path;

const EMBEDDED_SF_DOC: &str = include_str!("../data/sf_doc.json");

fn deserialize_string_lenient<'de, D>(deserializer: D) -> Result<String, D::Error>
where
    D: Deserializer<'de>,
{
    let val = serde_json::Value::deserialize(deserializer)?;
    Ok(match val {
        serde_json::Value::String(s) => s,
        serde_json::Value::Number(n) => n.to_string(),
        serde_json::Value::Bool(b) => b.to_string(),
        serde_json::Value::Array(arr) => arr
            .into_iter()
            .filter_map(|v| v.as_str().map(str::to_string))
            .collect::<Vec<_>>()
            .join(", "),
        _ => String::new(),
    })
}

fn deserialize_map_or_empty_seq<'de, D, V>(deserializer: D) -> Result<BTreeMap<String, V>, D::Error>
where
    V: Deserialize<'de>,
    D: Deserializer<'de>,
{
    struct MapOrEmptySeq<V>(PhantomData<V>);

    impl<'de, V> Visitor<'de> for MapOrEmptySeq<V>
    where
        V: Deserialize<'de>,
    {
        type Value = BTreeMap<String, V>;

        fn expecting(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
            formatter.write_str("a map or an empty sequence or null")
        }

        fn visit_unit<E>(self) -> Result<Self::Value, E>
        where
            E: de::Error,
        {
            Ok(BTreeMap::new())
        }

        fn visit_none<E>(self) -> Result<Self::Value, E>
        where
            E: de::Error,
        {
            Ok(BTreeMap::new())
        }

        fn visit_seq<A>(self, mut seq: A) -> Result<Self::Value, A::Error>
        where
            A: SeqAccess<'de>,
        {
            while let Some(de::IgnoredAny) = seq.next_element()? {}
            Ok(BTreeMap::new())
        }

        fn visit_map<M>(self, mut map: M) -> Result<Self::Value, M::Error>
        where
            M: MapAccess<'de>,
        {
            let mut result = BTreeMap::new();
            while let Some((k, v)) = map.next_entry()? {
                result.insert(k, v);
            }
            Ok(result)
        }
    }

    deserializer.deserialize_any(MapOrEmptySeq(PhantomData))
}

fn deserialize_vec_or_empty_map<'de, D, T>(deserializer: D) -> Result<Vec<T>, D::Error>
where
    T: Deserialize<'de>,
    D: Deserializer<'de>,
{
    struct VecOrEmptyMap<T>(PhantomData<T>);

    impl<'de, T> Visitor<'de> for VecOrEmptyMap<T>
    where
        T: Deserialize<'de>,
    {
        type Value = Vec<T>;

        fn expecting(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
            formatter.write_str("a sequence or an empty map or null")
        }

        fn visit_unit<E>(self) -> Result<Self::Value, E>
        where
            E: de::Error,
        {
            Ok(Vec::new())
        }

        fn visit_none<E>(self) -> Result<Self::Value, E>
        where
            E: de::Error,
        {
            Ok(Vec::new())
        }

        fn visit_seq<A>(self, mut seq: A) -> Result<Self::Value, A::Error>
        where
            A: SeqAccess<'de>,
        {
            let mut vec = Vec::new();
            while let Some(elem) = seq.next_element()? {
                vec.push(elem);
            }
            Ok(vec)
        }

        fn visit_map<M>(self, mut map: M) -> Result<Self::Value, M::Error>
        where
            M: MapAccess<'de>,
        {
            while let Some((de::IgnoredAny, de::IgnoredAny)) = map.next_entry()? {}
            Ok(Vec::new())
        }
    }

    deserializer.deserialize_any(VecOrEmptyMap(PhantomData))
}

#[derive(Debug, Clone, Deserialize)]
pub struct SfDoc {
    #[serde(rename = "Version", default, deserialize_with = "deserialize_string_lenient")]
    pub version: String,
    #[serde(rename = "Libraries", default, deserialize_with = "deserialize_map_or_empty_seq")]
    pub libraries: BTreeMap<String, LibraryDoc>,
    #[serde(rename = "Types", default, deserialize_with = "deserialize_map_or_empty_seq")]
    pub types: BTreeMap<String, TypeDoc>,
    #[serde(rename = "Hooks", default, deserialize_with = "deserialize_map_or_empty_seq")]
    pub hooks: BTreeMap<String, HookDoc>,
    #[serde(rename = "Directives", default, deserialize_with = "deserialize_map_or_empty_seq")]
    pub directives: BTreeMap<String, DirectiveDoc>,
}

#[derive(Debug, Clone, Deserialize, Default)]
pub struct LibraryDoc {
    #[serde(default, deserialize_with = "deserialize_string_lenient")]
    pub name: String,
    #[serde(default, deserialize_with = "deserialize_string_lenient")]
    pub description: String,
    #[serde(default, deserialize_with = "deserialize_string_lenient")]
    pub realm: String,
    #[serde(default, deserialize_with = "deserialize_string_lenient")]
    pub path: String,
    #[serde(default, deserialize_with = "deserialize_string_lenient")]
    pub class: String,
    #[serde(default, deserialize_with = "deserialize_map_or_empty_seq")]
    pub methods: BTreeMap<String, FunctionDoc>,
    #[serde(default, deserialize_with = "deserialize_map_or_empty_seq")]
    pub fields: BTreeMap<String, FieldDoc>,
    #[serde(default, deserialize_with = "deserialize_map_or_empty_seq")]
    pub tables: BTreeMap<String, TableDoc>,
}

#[derive(Debug, Clone, Deserialize, Default)]
pub struct TypeDoc {
    #[serde(default, deserialize_with = "deserialize_string_lenient")]
    pub name: String,
    #[serde(default, deserialize_with = "deserialize_string_lenient")]
    pub description: String,
    #[serde(default, deserialize_with = "deserialize_string_lenient")]
    pub realm: String,
    #[serde(default, deserialize_with = "deserialize_string_lenient")]
    pub path: String,
    #[serde(default, deserialize_with = "deserialize_string_lenient")]
    pub class: String,
    #[serde(default, deserialize_with = "deserialize_map_or_empty_seq")]
    pub methods: BTreeMap<String, FunctionDoc>,
}

#[derive(Debug, Clone, Deserialize, Default)]
pub struct FunctionDoc {
    #[serde(default, deserialize_with = "deserialize_string_lenient")]
    pub name: String,
    #[serde(default, deserialize_with = "deserialize_string_lenient")]
    pub description: String,
    #[serde(default, deserialize_with = "deserialize_string_lenient")]
    pub realm: String,
    #[serde(default, deserialize_with = "deserialize_string_lenient")]
    pub path: String,
    #[serde(default, deserialize_with = "deserialize_string_lenient")]
    pub class: String,
    #[serde(default, deserialize_with = "deserialize_vec_or_empty_map")]
    pub params: Vec<ParamDoc>,
    #[serde(default, deserialize_with = "deserialize_vec_or_empty_map")]
    pub returns: Vec<ReturnDoc>,
}

#[derive(Debug, Clone, Deserialize, Default)]
pub struct FieldDoc {
    #[serde(default, deserialize_with = "deserialize_string_lenient")]
    pub name: String,
    #[serde(default, deserialize_with = "deserialize_string_lenient")]
    pub description: String,
    #[serde(default, deserialize_with = "deserialize_string_lenient")]
    pub realm: String,
    #[serde(default, deserialize_with = "deserialize_string_lenient")]
    pub path: String,
    #[serde(rename = "type", default, deserialize_with = "deserialize_string_lenient")]
    pub r#type: String,
    #[serde(default, deserialize_with = "deserialize_string_lenient")]
    pub value: String,
    #[serde(default, deserialize_with = "deserialize_string_lenient")]
    pub class: String,
}

#[derive(Debug, Clone, Deserialize, Default)]
pub struct TableDoc {
    #[serde(default, deserialize_with = "deserialize_string_lenient")]
    pub name: String,
    #[serde(default, deserialize_with = "deserialize_string_lenient")]
    pub description: String,
    #[serde(default, deserialize_with = "deserialize_string_lenient")]
    pub realm: String,
    #[serde(default, deserialize_with = "deserialize_string_lenient")]
    pub path: String,
    #[serde(default, deserialize_with = "deserialize_vec_or_empty_map")]
    pub fields: Vec<TableFieldDoc>,
}

#[derive(Debug, Clone, Deserialize, Default)]
pub struct TableFieldDoc {
    #[serde(default, deserialize_with = "deserialize_string_lenient")]
    pub name: String,
    #[serde(default, deserialize_with = "deserialize_string_lenient")]
    pub description: String,
    #[serde(rename = "type", default, deserialize_with = "deserialize_string_lenient")]
    pub r#type: String,
}

#[derive(Debug, Clone, Deserialize, Default)]
pub struct HookDoc {
    #[serde(default, deserialize_with = "deserialize_string_lenient")]
    pub name: String,
    #[serde(default, deserialize_with = "deserialize_string_lenient")]
    pub description: String,
    #[serde(default, deserialize_with = "deserialize_string_lenient")]
    pub realm: String,
    #[serde(default, deserialize_with = "deserialize_string_lenient")]
    pub path: String,
    #[serde(default, deserialize_with = "deserialize_vec_or_empty_map")]
    pub params: Vec<ParamDoc>,
    #[serde(default, deserialize_with = "deserialize_vec_or_empty_map")]
    pub returns: Vec<ReturnDoc>,
}

#[derive(Debug, Clone, Deserialize, Default)]
pub struct DirectiveDoc {
    #[serde(default, deserialize_with = "deserialize_string_lenient")]
    pub name: String,
    #[serde(default, deserialize_with = "deserialize_string_lenient")]
    pub description: String,
    #[serde(default, deserialize_with = "deserialize_string_lenient")]
    pub realm: String,
    #[serde(default, deserialize_with = "deserialize_string_lenient")]
    pub path: String,
}

#[derive(Debug, Clone, Deserialize, Default)]
pub struct ParamDoc {
    #[serde(rename = "type", default, deserialize_with = "deserialize_string_lenient")]
    pub r#type: String,
    #[serde(default, deserialize_with = "deserialize_string_lenient")]
    pub name: String,
    #[serde(default, deserialize_with = "deserialize_string_lenient")]
    pub value: String,
    #[serde(default, deserialize_with = "deserialize_string_lenient")]
    pub description: String,
}

#[derive(Debug, Clone, Deserialize, Default)]
pub struct ReturnDoc {
    #[serde(rename = "type", default, deserialize_with = "deserialize_string_lenient")]
    pub r#type: String,
    #[serde(default, deserialize_with = "deserialize_string_lenient")]
    pub value: String,
    #[serde(default, deserialize_with = "deserialize_string_lenient")]
    pub description: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct SearchHit {
    pub name: String,
    pub category: String,
    pub realm: String,
    pub summary: String,
    pub score: u32,
}

#[derive(Debug, Clone, Serialize)]
pub struct SectionEntry {
    pub name: String,
    pub realm: String,
    pub description: String,
}

pub struct DocsIndex {
    pub doc: SfDoc,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MemberCheck {
    NotALibrary,
    Found { realm: String },
    WrongCase { suggestion: String, realm: String },
    Unknown,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HookCheck {
    Found { realm: String },
    GluaAlias { suggestion: String },
    Unknown,
}

impl DocsIndex {
    pub fn from_embedded() -> Result<Self, String> {
        Self::from_json_str(EMBEDDED_SF_DOC)
    }

    pub fn from_file(path: &Path) -> Result<Self, String> {
        let content = std::fs::read_to_string(path)
            .map_err(|e| format!("Failed to read docs file {}: {}", path.display(), e))?;
        Self::from_json_str(&content)
    }

    pub fn from_json_str(json: &str) -> Result<Self, String> {
        let doc: SfDoc = serde_json::from_str(json)
            .map_err(|e| format!("Failed to parse sf_doc.json: {}", e))?;
        Ok(Self { doc })
    }

    pub fn search(
        &self,
        query: &str,
        category: Option<&str>,
        realm: Option<&str>,
        limit: usize,
    ) -> Vec<SearchHit> {
        let q = query.trim().to_ascii_lowercase();
        if q.is_empty() {
            return Vec::new();
        }
        let cat_filter = category.map(|c| c.trim().to_ascii_lowercase());
        let realm_filter = realm
            .map(|r| r.trim().to_ascii_lowercase())
            .filter(|r| !r.is_empty() && r != "all");
        let max_results = if limit == 0 { 15 } else { limit.min(100) };

        let mut hits: Vec<SearchHit> = Vec::new();

        let allow_cat = |c: &str| -> bool {
            match &cat_filter {
                None => true,
                Some(f) if f == "all" || f.is_empty() => true,
                Some(f) => f == c,
            }
        };

        if allow_cat("library") || allow_cat("libraries") {
            for (lib_name, lib) in &self.doc.libraries {
                let lib_realm = normalize_realm(&lib.realm);
                if realm_matches(&lib_realm, realm_filter.as_deref()) {
                    if let Some(score) = score_match(&q, lib_name, lib_name, &lib.description) {
                        hits.push(SearchHit {
                            name: lib_name.clone(),
                            category: "library".to_string(),
                            realm: lib_realm,
                            summary: first_line(&lib.description),
                            score,
                        });
                    }
                }

                for (m_name, func) in &lib.methods {
                    let f_realm = normalize_realm(if func.realm.is_empty() { &lib.realm } else { &func.realm });
                    if !realm_matches(&f_realm, realm_filter.as_deref()) {
                        continue;
                    }
                    let qualified = if lib_name == "builtins" {
                        m_name.clone()
                    } else {
                        format!("{}.{}", lib_name, m_name)
                    };
                    if let Some(score) = score_match(&q, m_name, &qualified, &func.description) {
                        hits.push(SearchHit {
                            name: qualified,
                            category: if lib_name == "builtins" {
                                "builtin".to_string()
                            } else {
                                "library_function".to_string()
                            },
                            realm: f_realm,
                            summary: first_line(&func.description),
                            score,
                        });
                    }
                }

                for (f_name, field) in &lib.fields {
                    let f_realm = normalize_realm(if field.realm.is_empty() { &lib.realm } else { &field.realm });
                    if !realm_matches(&f_realm, realm_filter.as_deref()) {
                        continue;
                    }
                    let qualified = if lib_name == "builtins" {
                        f_name.clone()
                    } else {
                        format!("{}.{}", lib_name, f_name)
                    };
                    if let Some(score) = score_match(&q, f_name, &qualified, &field.description) {
                        hits.push(SearchHit {
                            name: qualified,
                            category: "library_field".to_string(),
                            realm: f_realm,
                            summary: first_line(&field.description),
                            score,
                        });
                    }
                }

                for (t_name, table) in &lib.tables {
                    let t_realm = normalize_realm(if table.realm.is_empty() { &lib.realm } else { &table.realm });
                    if !realm_matches(&t_realm, realm_filter.as_deref()) {
                        continue;
                    }
                    let qualified = format!("{}.{}", lib_name, t_name);
                    if let Some(score) = score_match(&q, t_name, &qualified, &table.description) {
                        hits.push(SearchHit {
                            name: qualified,
                            category: "library_table".to_string(),
                            realm: t_realm,
                            summary: first_line(&table.description),
                            score,
                        });
                    }
                }
            }
        }

        if allow_cat("type") || allow_cat("types") {
            for (type_name, ty) in &self.doc.types {
                let t_realm = normalize_realm(&ty.realm);
                if realm_matches(&t_realm, realm_filter.as_deref()) {
                    if let Some(score) = score_match(&q, type_name, type_name, &ty.description) {
                        hits.push(SearchHit {
                            name: type_name.clone(),
                            category: "type".to_string(),
                            realm: t_realm,
                            summary: first_line(&ty.description),
                            score,
                        });
                    }
                }

                for (m_name, func) in &ty.methods {
                    let m_realm = normalize_realm(if func.realm.is_empty() { &ty.realm } else { &func.realm });
                    if !realm_matches(&m_realm, realm_filter.as_deref()) {
                        continue;
                    }
                    let qualified = format!("{}:{}", type_name, m_name);
                    if let Some(score) = score_match(&q, m_name, &qualified, &func.description) {
                        hits.push(SearchHit {
                            name: qualified,
                            category: "type_method".to_string(),
                            realm: m_realm,
                            summary: first_line(&func.description),
                            score,
                        });
                    }
                }
            }
        }

        if allow_cat("hook") || allow_cat("hooks") {
            for (hook_name, hook) in &self.doc.hooks {
                let h_realm = normalize_realm(&hook.realm);
                if !realm_matches(&h_realm, realm_filter.as_deref()) {
                    continue;
                }
                if let Some(score) = score_match(&q, hook_name, hook_name, &hook.description) {
                    hits.push(SearchHit {
                        name: hook_name.clone(),
                        category: "hook".to_string(),
                        realm: h_realm,
                        summary: first_line(&hook.description),
                        score,
                    });
                }
            }
        }

        if allow_cat("directive") || allow_cat("directives") {
            for (dir_name, dir) in &self.doc.directives {
                let d_realm = normalize_realm(&dir.realm);
                if !realm_matches(&d_realm, realm_filter.as_deref()) {
                    continue;
                }
                let qualified = format!("--@{}", dir_name);
                if let Some(score) = score_match(&q, dir_name, &qualified, &dir.description) {
                    hits.push(SearchHit {
                        name: qualified,
                        category: "directive".to_string(),
                        realm: d_realm,
                        summary: first_line(&dir.description),
                        score,
                    });
                }
            }
        }

        hits.sort_by(|a, b| b.score.cmp(&a.score).then_with(|| a.name.cmp(&b.name)));
        hits.truncate(max_results);
        hits
    }

    pub fn get_item(&self, name: &str) -> Option<String> {
        let trimmed = name.trim();
        if trimmed.is_empty() {
            return None;
        }

        let dir_key = trimmed.strip_prefix("--@").unwrap_or(trimmed);
        if let Some(dir) = self.find_ci(&self.doc.directives, dir_key) {
            return Some(format_directive(dir.0, dir.1));
        }

        if let Some((owner, member)) = trimmed.split_once(':') {
            if let Some((t_name, ty)) = self.find_ci(&self.doc.types, owner) {
                if let Some((m_name, func)) = self.find_ci(&ty.methods, member) {
                    return Some(format_function(&format!("{}:{}", t_name, m_name), "type_method", &ty.realm, func));
                }
            }
        }

        if let Some((owner, member)) = trimmed.split_once('.') {
            if let Some((l_name, lib)) = self.find_ci(&self.doc.libraries, owner) {
                if let Some((m_name, func)) = self.find_ci(&lib.methods, member) {
                    return Some(format_function(&format!("{}.{}", l_name, m_name), "library_function", &lib.realm, func));
                }
                if let Some((f_name, field)) = self.find_ci(&lib.fields, member) {
                    return Some(format_field(&format!("{}.{}", l_name, f_name), &lib.realm, field));
                }
                if let Some((t_name, table)) = self.find_ci(&lib.tables, member) {
                    return Some(format_table(&format!("{}.{}", l_name, t_name), &lib.realm, table));
                }
            }
            if let Some((t_name, ty)) = self.find_ci(&self.doc.types, owner) {
                if let Some((m_name, func)) = self.find_ci(&ty.methods, member) {
                    return Some(format_function(&format!("{}:{}", t_name, m_name), "type_method", &ty.realm, func));
                }
            }
        }

        if let Some(builtins) = self.doc.libraries.get("builtins") {
            if let Some((m_name, func)) = self.find_ci(&builtins.methods, trimmed) {
                return Some(format_function(m_name, "builtin", &builtins.realm, func));
            }
            if let Some((f_name, field)) = self.find_ci(&builtins.fields, trimmed) {
                return Some(format_field(f_name, &builtins.realm, field));
            }
            if let Some((t_name, table)) = self.find_ci(&builtins.tables, trimmed) {
                return Some(format_table(t_name, &builtins.realm, table));
            }
        }

        if let Some((l_name, lib)) = self.find_ci(&self.doc.libraries, trimmed) {
            return Some(format_library(l_name, lib));
        }
        if let Some((t_name, ty)) = self.find_ci(&self.doc.types, trimmed) {
            return Some(format_type(t_name, ty));
        }
        if let Some((h_name, hook)) = self.find_ci(&self.doc.hooks, trimmed) {
            return Some(format_hook(h_name, hook));
        }

        None
    }

    pub fn list_section(
        &self,
        section: &str,
        realm: Option<&str>,
    ) -> Result<Vec<SectionEntry>, String> {
        let realm_filter = realm
            .map(|r| r.trim().to_ascii_lowercase())
            .filter(|r| !r.is_empty() && r != "all");

        let mut entries = Vec::new();
        match section.trim().to_ascii_lowercase().as_str() {
            "libraries" | "library" => {
                for (name, lib) in &self.doc.libraries {
                    let r = normalize_realm(&lib.realm);
                    if realm_matches(&r, realm_filter.as_deref()) {
                        entries.push(SectionEntry {
                            name: name.clone(),
                            realm: r,
                            description: first_line(&lib.description),
                        });
                    }
                }
            }
            "types" | "type" => {
                for (name, ty) in &self.doc.types {
                    let r = normalize_realm(&ty.realm);
                    if realm_matches(&r, realm_filter.as_deref()) {
                        entries.push(SectionEntry {
                            name: name.clone(),
                            realm: r,
                            description: first_line(&ty.description),
                        });
                    }
                }
            }
            "hooks" | "hook" => {
                for (name, hook) in &self.doc.hooks {
                    let r = normalize_realm(&hook.realm);
                    if realm_matches(&r, realm_filter.as_deref()) {
                        entries.push(SectionEntry {
                            name: name.clone(),
                            realm: r,
                            description: first_line(&hook.description),
                        });
                    }
                }
            }
            "directives" | "directive" => {
                for (name, dir) in &self.doc.directives {
                    let r = normalize_realm(&dir.realm);
                    if realm_matches(&r, realm_filter.as_deref()) {
                        entries.push(SectionEntry {
                            name: format!("--@{}", name),
                            realm: r,
                            description: first_line(&dir.description),
                        });
                    }
                }
            }
            other => {
                return Err(format!(
                    "Unknown section '{}'. Expected one of: libraries, types, hooks, directives",
                    other
                ));
            }
        }
        Ok(entries)
    }

    pub fn globals_for_realm(&self, realm: &str) -> Vec<String> {
        let target = normalize_realm(realm);
        let filter = if target == "shared" {
            None
        } else {
            Some(target.as_str())
        };

        let mut globals = BTreeSet::new();

        for core in [
            "_G",
            "SERVER",
            "CLIENT",
            "assert",
            "error",
            "ipairs",
            "next",
            "pairs",
            "pcall",
            "select",
            "tonumber",
            "tostring",
            "type",
            "unpack",
            "xpcall",
            "setmetatable",
            "getmetatable",
            "rawget",
            "rawset",
            "rawequal",
            "print",
            "loadstring",
            "bit",
            "math",
            "string",
            "table",
            "coroutine",
        ] {
            globals.insert(core.to_string());
        }

        for (lib_name, lib) in &self.doc.libraries {
            if lib_name == "builtins" {
                for (m_name, func) in &lib.methods {
                    let r = normalize_realm(if func.realm.is_empty() { &lib.realm } else { &func.realm });
                    if realm_matches_or_all_shared(&r, filter) && is_valid_lua_ident(m_name) {
                        globals.insert(m_name.clone());
                    }
                }
                for (f_name, field) in &lib.fields {
                    let r = normalize_realm(if field.realm.is_empty() { &lib.realm } else { &field.realm });
                    if realm_matches_or_all_shared(&r, filter) && is_valid_lua_ident(f_name) {
                        globals.insert(f_name.clone());
                    }
                }
                for (t_name, table) in &lib.tables {
                    let r = normalize_realm(if table.realm.is_empty() { &lib.realm } else { &table.realm });
                    if realm_matches_or_all_shared(&r, filter) && is_valid_lua_ident(t_name) {
                        globals.insert(t_name.clone());
                    }
                }
            } else {
                let r = normalize_realm(&lib.realm);
                if realm_matches_or_all_shared(&r, filter) && is_valid_lua_ident(lib_name) {
                    globals.insert(lib_name.clone());
                }
            }
        }

        globals.into_iter().collect()
    }

    pub fn directive_names(&self) -> HashSet<String> {
        self.doc
            .directives
            .keys()
            .map(|k| k.to_ascii_lowercase())
            .collect()
    }

    pub fn library_member_check(&self, lib_name: &str, member: &str) -> MemberCheck {
        if lib_name == "builtins" {
            return MemberCheck::NotALibrary;
        }
        let Some(lib) = self.doc.libraries.get(lib_name) else {
            return MemberCheck::NotALibrary;
        };

        if let Some(f) = lib.methods.get(member) {
            return MemberCheck::Found {
                realm: normalize_realm(if f.realm.is_empty() { &lib.realm } else { &f.realm }),
            };
        }
        if let Some(f) = lib.fields.get(member) {
            return MemberCheck::Found {
                realm: normalize_realm(if f.realm.is_empty() { &lib.realm } else { &f.realm }),
            };
        }
        if let Some(t) = lib.tables.get(member) {
            return MemberCheck::Found {
                realm: normalize_realm(if t.realm.is_empty() { &lib.realm } else { &t.realm }),
            };
        }

        if let Some((k, f)) = self.find_ci(&lib.methods, member) {
            return MemberCheck::WrongCase {
                suggestion: k.clone(),
                realm: normalize_realm(if f.realm.is_empty() { &lib.realm } else { &f.realm }),
            };
        }
        if let Some((k, f)) = self.find_ci(&lib.fields, member) {
            return MemberCheck::WrongCase {
                suggestion: k.clone(),
                realm: normalize_realm(if f.realm.is_empty() { &lib.realm } else { &f.realm }),
            };
        }
        if let Some((k, t)) = self.find_ci(&lib.tables, member) {
            return MemberCheck::WrongCase {
                suggestion: k.clone(),
                realm: normalize_realm(if t.realm.is_empty() { &lib.realm } else { &t.realm }),
            };
        }

        if matches!(
            lib_name,
            "math" | "string" | "table" | "coroutine" | "bit" | "os" | "debug"
        ) {
            return MemberCheck::Found {
                realm: normalize_realm(&lib.realm),
            };
        }

        MemberCheck::Unknown
    }

    pub fn type_method_case_suggestion(&self, method: &str) -> Option<String> {
        for ty in self.doc.types.values() {
            if ty.methods.contains_key(method) {
                return None;
            }
        }
        let lower = method.to_ascii_lowercase();
        for ty in self.doc.types.values() {
            if let Some((exact, _)) = ty
                .methods
                .iter()
                .find(|(k, _)| k.to_ascii_lowercase() == lower)
            {
                return Some(exact.clone());
            }
        }
        None
    }

    pub fn hook_check(&self, name: &str) -> HookCheck {
        if let Some((_, h)) = self.find_ci(&self.doc.hooks, name) {
            return HookCheck::Found {
                realm: normalize_realm(&h.realm),
            };
        }
        let glua_alias = match name.to_ascii_lowercase().as_str() {
            "hudpaint" | "hudpaintbackground" => Some("drawhud"),
            "initpostentity" => Some("initialize"),
            _ => None,
        };
        if let Some(suggestion) = glua_alias {
            return HookCheck::GluaAlias {
                suggestion: suggestion.to_string(),
            };
        }
        HookCheck::Unknown
    }

    fn find_ci<'a, V>(&self, map: &'a BTreeMap<String, V>, key: &str) -> Option<(&'a String, &'a V)> {
        if let Some((k, v)) = map.get_key_value(key) {
            return Some((k, v));
        }
        let lower = key.to_ascii_lowercase();
        map.iter().find(|(k, _)| k.to_ascii_lowercase() == lower)
    }
}

pub fn is_valid_lua_ident(s: &str) -> bool {
    let mut chars = s.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    if !(first.is_ascii_alphabetic() || first == '_') {
        return false;
    }
    chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
}

fn normalize_realm(realm: &str) -> String {
    let r = realm.trim().to_ascii_lowercase();
    if r.is_empty() {
        "shared".to_string()
    } else {
        r
    }
}

fn realm_matches(item_realm: &str, filter: Option<&str>) -> bool {
    match filter {
        None => true,
        Some("shared") => item_realm == "shared",
        Some("server") => item_realm == "server" || item_realm == "shared",
        Some("client") => item_realm == "client" || item_realm == "shared",
        Some(other) => item_realm == other,
    }
}

fn realm_matches_or_all_shared(item_realm: &str, filter: Option<&str>) -> bool {
    match filter {
        None => true,
        Some(f) => realm_matches(item_realm, Some(f)),
    }
}

fn score_match(query_lower: &str, short_name: &str, qualified: &str, description: &str) -> Option<u32> {
    let short_l = short_name.to_ascii_lowercase();
    let qual_l = qualified.to_ascii_lowercase();
    let desc_l = description.to_ascii_lowercase();

    if qual_l == query_lower || short_l == query_lower {
        Some(1000)
    } else if qual_l.starts_with(query_lower) || short_l.starts_with(query_lower) {
        Some(700)
    } else if qual_l.contains(query_lower) || short_l.contains(query_lower) {
        Some(400)
    } else if desc_l.contains(query_lower) {
        Some(100)
    } else {
        None
    }
}

fn first_line(s: &str) -> String {
    s.trim()
        .lines()
        .next()
        .unwrap_or("")
        .trim()
        .to_string()
}

fn format_params(params: &[ParamDoc]) -> String {
    params
        .iter()
        .map(|p| {
            if p.r#type.is_empty() {
                p.name.clone()
            } else if p.name.is_empty() {
                p.r#type.clone()
            } else {
                format!("{} {}", p.r#type, p.name)
            }
        })
        .collect::<Vec<_>>()
        .join(", ")
}

fn format_function(name: &str, category: &str, fallback_realm: &str, func: &FunctionDoc) -> String {
    let realm = normalize_realm(if func.realm.is_empty() { fallback_realm } else { &func.realm });
    let mut out = format!("### `{}` ({}, realm: `{}`)\n", name, category, realm);
    if !func.path.is_empty() {
        out.push_str(&format!("Source: `{}`\n", func.path));
    }
    out.push_str(&format!("Signature: `{}({})`\n", name, format_params(&func.params)));
    if !func.description.trim().is_empty() {
        out.push_str(&format!("\n{}\n", func.description.trim()));
    }
    if !func.params.is_empty() {
        out.push_str("\n**Parameters:**\n");
        for p in &func.params {
            let desc = if p.description.trim().is_empty() {
                p.value.trim()
            } else {
                p.description.trim()
            };
            out.push_str(&format!("- `{}` (`{}`): {}\n", p.name, p.r#type, desc));
        }
    }
    if !func.returns.is_empty() {
        out.push_str("\n**Returns:**\n");
        for r in &func.returns {
            let desc = if r.description.trim().is_empty() {
                r.value.trim()
            } else {
                r.description.trim()
            };
            out.push_str(&format!("- `{}`: {}\n", r.r#type, desc));
        }
    }
    out
}

fn format_field(name: &str, fallback_realm: &str, field: &FieldDoc) -> String {
    let realm = normalize_realm(if field.realm.is_empty() { fallback_realm } else { &field.realm });
    let mut out = format!("### `{}` (field, realm: `{}`)\n", name, realm);
    if !field.r#type.is_empty() {
        out.push_str(&format!("Type: `{}`\n", field.r#type));
    }
    if !field.path.is_empty() {
        out.push_str(&format!("Source: `{}`\n", field.path));
    }
    if !field.description.trim().is_empty() {
        out.push_str(&format!("\n{}\n", field.description.trim()));
    } else if !field.value.trim().is_empty() {
        out.push_str(&format!("\n{}\n", field.value.trim()));
    }
    out
}

fn format_table(name: &str, fallback_realm: &str, table: &TableDoc) -> String {
    let realm = normalize_realm(if table.realm.is_empty() { fallback_realm } else { &table.realm });
    let mut out = format!("### `{}` (table, realm: `{}`)\n", name, realm);
    if !table.path.is_empty() {
        out.push_str(&format!("Source: `{}`\n", table.path));
    }
    if !table.description.trim().is_empty() {
        out.push_str(&format!("\n{}\n", table.description.trim()));
    }
    if !table.fields.is_empty() {
        out.push_str("\n**Fields:**\n");
        for f in &table.fields {
            if f.r#type.is_empty() {
                out.push_str(&format!("- `{}`: {}\n", f.name, f.description.trim()));
            } else {
                out.push_str(&format!("- `{}` (`{}`): {}\n", f.name, f.r#type, f.description.trim()));
            }
        }
    }
    out
}

fn format_library(name: &str, lib: &LibraryDoc) -> String {
    let realm = normalize_realm(&lib.realm);
    let mut out = format!("### `{}` (library, realm: `{}`)\n", name, realm);
    if !lib.path.is_empty() {
        out.push_str(&format!("Source: `{}`\n", lib.path));
    }
    if !lib.description.trim().is_empty() {
        out.push_str(&format!("\n{}\n", lib.description.trim()));
    }
    if !lib.methods.is_empty() {
        let names: Vec<_> = lib.methods.keys().cloned().collect();
        out.push_str(&format!("\n**Methods ({}):** {}\n", names.len(), names.join(", ")));
    }
    if !lib.fields.is_empty() {
        let names: Vec<_> = lib.fields.keys().cloned().collect();
        out.push_str(&format!("\n**Fields ({}):** {}\n", names.len(), names.join(", ")));
    }
    if !lib.tables.is_empty() {
        let names: Vec<_> = lib.tables.keys().cloned().collect();
        out.push_str(&format!("\n**Tables ({}):** {}\n", names.len(), names.join(", ")));
    }
    out
}

fn format_type(name: &str, ty: &TypeDoc) -> String {
    let realm = normalize_realm(&ty.realm);
    let mut out = format!("### `{}` (type, realm: `{}`)\n", name, realm);
    if !ty.path.is_empty() {
        out.push_str(&format!("Source: `{}`\n", ty.path));
    }
    if !ty.description.trim().is_empty() {
        out.push_str(&format!("\n{}\n", ty.description.trim()));
    }
    if !ty.methods.is_empty() {
        let names: Vec<_> = ty.methods.keys().cloned().collect();
        out.push_str(&format!("\n**Methods ({}):** {}\n", names.len(), names.join(", ")));
    }
    out
}

fn format_hook(name: &str, hook: &HookDoc) -> String {
    let realm = normalize_realm(&hook.realm);
    let mut out = format!("### `{}` (hook, realm: `{}`)\n", name, realm);
    if !hook.path.is_empty() {
        out.push_str(&format!("Source: `{}`\n", hook.path));
    }
    if !hook.description.trim().is_empty() {
        out.push_str(&format!("\n{}\n", hook.description.trim()));
    }
    if !hook.params.is_empty() {
        out.push_str("\n**Parameters:**\n");
        for p in &hook.params {
            let desc = if p.description.trim().is_empty() {
                p.value.trim()
            } else {
                p.description.trim()
            };
            out.push_str(&format!("- `{}` (`{}`): {}\n", p.name, p.r#type, desc));
        }
    }
    if !hook.returns.is_empty() {
        out.push_str("\n**Returns:**\n");
        for r in &hook.returns {
            let desc = if r.description.trim().is_empty() {
                r.value.trim()
            } else {
                r.description.trim()
            };
            out.push_str(&format!("- `{}`: {}\n", r.r#type, desc));
        }
    }
    out
}

fn format_directive(name: &str, dir: &DirectiveDoc) -> String {
    let realm = normalize_realm(&dir.realm);
    let mut out = format!("### `--@{}` (directive, realm: `{}`)\n", name, realm);
    if !dir.path.is_empty() {
        out.push_str(&format!("Source: `{}`\n", dir.path));
    }
    if !dir.description.trim().is_empty() {
        out.push_str(&format!("\n{}\n", dir.description.trim()));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn embedded_docs_parse_completely() {
        let index = DocsIndex::from_embedded().expect("embedded sf_doc.json should parse");
        assert!(index.doc.libraries.len() >= 40);
        assert!(index.doc.types.len() >= 30);
        assert!(index.doc.hooks.len() >= 100);
        assert!(index.doc.directives.len() >= 10);
    }

    #[test]
    fn exact_lookups_work() {
        let index = DocsIndex::from_embedded().unwrap();
        assert!(index.get_item("render.drawRect").is_some());
        assert!(index.get_item("Entity:localToWorld").is_some());
        assert!(index.get_item("PlayerEnteredVehicle").is_some());
        assert!(index.get_item("--@shared").is_some());
        assert!(index.get_item("owner").is_some());
    }

    #[test]
    fn globals_for_shared_realm_exclude_glua() {
        let index = DocsIndex::from_embedded().unwrap();
        let globals: HashSet<String> = index.globals_for_realm("shared").into_iter().collect();
        for expected in ["owner", "chip", "render", "net", "SERVER", "CLIENT"] {
            assert!(globals.contains(expected), "missing expected global {}", expected);
        }
        assert!(!globals.contains("LocalPlayer"));
        assert!(!globals.contains("ents"));
    }
}
