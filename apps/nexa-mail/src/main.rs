fn main() -> anyhow::Result<()> {
    nexa_mail::run_with_args(std::env::args().skip(1).collect())
}
