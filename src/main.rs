use starfallex_mcp_server::docs::DocsIndex;
use starfallex_mcp_server::mcp::McpServer;
use std::path::PathBuf;

fn resolve_docs_path() -> Option<PathBuf> {
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        if arg == "--docs" {
            if let Some(p) = args.next() {
                return Some(PathBuf::from(p));
            }
        } else if let Some(p) = arg.strip_prefix("--docs=") {
            return Some(PathBuf::from(p));
        }
    }
    std::env::var_os("STARFALL_DOC_PATH").map(PathBuf::from)
}

fn main() {
    let docs = match resolve_docs_path() {
        Some(path) => DocsIndex::from_file(&path),
        None => DocsIndex::from_embedded(),
    };

    let docs = match docs {
        Ok(d) => d,
        Err(e) => {
            eprintln!("starfallex-mcp-server startup error: {}", e);
            std::process::exit(1);
        }
    };

    if let Err(e) = McpServer::new(&docs).run_stdio() {
        eprintln!("starfallex-mcp-server I/O error: {}", e);
        std::process::exit(1);
    }
}
