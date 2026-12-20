fn main() -> anyhow::Result<()> {
    nexa_how_why::run_with_args(std::env::args().skip(1).collect())
}
