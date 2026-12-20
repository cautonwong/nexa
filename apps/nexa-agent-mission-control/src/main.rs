fn main() -> anyhow::Result<()> {
    nexa_agent_mission_control::run_with_args(std::env::args().skip(1).collect())
}
