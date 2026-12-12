// sqlx::migrate! embeds ../../migrations at compile time. Without this,
// cargo does not notice a newly added migration file and keeps a binary
// that silently lacks it.
fn main() {
    println!("cargo:rerun-if-changed=../../migrations");
}
