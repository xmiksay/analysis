// rust-embed bakes `frontend/dist` into release builds, but cargo does not track that folder:
// a rebuilt SPA (new hashed file names) would otherwise leave a stale binary. Watching the
// directory re-runs this script — and recompiles the crate — whenever the SPA changes.
// An empty directory is created when the frontend was never built, so the backend still
// compiles (SPA routes then answer 503 "frontend not built").
fn main() {
    std::fs::create_dir_all("frontend/dist").expect("create frontend/dist for rust-embed");
    println!("cargo:rerun-if-changed=frontend/dist");
}
