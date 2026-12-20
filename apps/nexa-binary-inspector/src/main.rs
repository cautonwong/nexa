fn main() -> anyhow::Result<()> {
    nexa_binary_inspector::run_with_args(std::env::args().skip(1).collect())
}
