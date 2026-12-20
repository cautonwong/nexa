fn main() -> anyhow::Result<()> {
    nexa_data_studio::run_with_args(std::env::args().skip(1).collect())
}
