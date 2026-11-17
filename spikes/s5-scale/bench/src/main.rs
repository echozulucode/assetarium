//! WP-S5 bench: scan/rescan/persist/hash at collection size, and search engines A (in-memory), B1/B2 (FTS5).
mod bench;
mod catalog;
mod fts;
mod gen;
mod query;
mod ranking;
mod scan;
mod util;

fn main() {
    let argv: Vec<String> = std::env::args().skip(1).collect();
    let Some(cmd) = argv.first().cloned() else {
        eprintln!("usage: s5-bench gen|scan|hash|walk|build|query|page|open|project [--k v ...]");
        std::process::exit(2);
    };
    let a = util::Args::parse(&argv[1..]);
    match cmd.as_str() {
        "gen" => gen::run(&a),
        "scan" => scan::scan(&a),
        "hash" => scan::hash(&a),
        "walk" => scan::walk(&a),
        "build" => bench::build(&a),
        "query" => bench::query(&a),
        "page" => bench::page(&a),
        "open" => bench::open_cmd(&a),
        "project" => bench::project(&a),
        _ => {
            eprintln!("unknown command {cmd}");
            std::process::exit(2);
        }
    }
}
