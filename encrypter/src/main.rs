mod arithmetic;
mod command;
mod decrypt;
mod encrypt;
mod simulation;

fn main() -> anyhow::Result<()> {
    command::run()
}
