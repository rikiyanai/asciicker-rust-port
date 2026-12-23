use std::io::{self, IsTerminal};
use std::process::ExitCode;

use asciicker_viewer::cli::{ContractArgs, execute};
use asciicker_viewer::{root, terminal::window_size};
use clap::Parser;

const SIZE: (usize, usize) = (180, 48);

fn main() -> ExitCode {
    let mut args = ContractArgs::parse();
    args.once |= !io::stdin().is_terminal();
    let root = root();
    let contract = args.contract(&root);
    execute(args.program(&root, contract, window_size(SIZE).0), SIZE)
}
