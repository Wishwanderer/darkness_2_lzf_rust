//! Writes the synthetic inputs of the parity vectors to a directory, so that
//! `tools/record_vectors.sh` can run d2p.exe on them.
//!
//! cargo run --release --example gen_vectors -- <dir>

fn main() {
    let dir = std::env::args()
        .nth(1)
        .unwrap_or_else(|| "vectors-in".into());
    let dir = std::path::Path::new(&dir);
    std::fs::create_dir_all(dir).unwrap();
    for (name, input, toc, mb) in d2p::synth::all() {
        std::fs::write(dir.join(format!("{name}.bin")), &input).unwrap();
        if let Some(t) = toc {
            std::fs::write(dir.join(format!("{name}.toc")), &t).unwrap();
        }
        println!("{name} {mb}");
    }
}
