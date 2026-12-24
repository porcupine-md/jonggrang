fn main() -> std::io::Result<()> {
    candi::run(std::env::args_os().collect())
}
