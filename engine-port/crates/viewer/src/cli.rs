//! The command lines of the two viewers.

use std::io::{self, IsTerminal};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use clap::Parser;

use crate::anchor::{Files, Inspector};
use crate::browser::{Browser, DumpRequest, dump, find_asset};
use crate::contract::Contract;
use crate::contract_view::{Microscope, Options, Viewer};
use crate::terminal::{Console, Terminal, print};
use crate::uv_data::UvData;
use crate::{Error, Result, data_file, fail, ledger};

pub const CONTRACT_DATA: &str = "source_layer_contract.json.gz";
pub const INSPECTOR_DATA: &str = "uv_body_inspector.json.gz";

/// Folder of the cell contract inside the folder of the evidence.
pub const CELL_CONTRACT: &str = "upstream_xp_cell_contract";

type Session = Box<dyn FnOnce(&mut dyn Terminal) -> Result<()>>;

/// What the arguments ask for.
pub enum Program {
    /// A text for standard output, line end included.
    Print(String),
    /// Screens and keys until the user quits.
    Run(Session),
}

/// Why a program ends early, and its exit code.
#[derive(Debug)]
pub struct Failure {
    pub code: u8,
    pub text: String,
}

fn failure(code: u8) -> impl Fn(Error) -> Failure {
    move |Error(text)| Failure { code, text }
}

/// Runs a program on the real terminal.
pub fn execute(program: std::result::Result<Program, Failure>, size: (usize, usize)) -> ExitCode {
    let result = program.and_then(|program| {
        let lost = |error: io::Error| failure(1)(Error(format!("terminal: {error}")));
        match program {
            Program::Print(text) => print(&text).map_err(lost),
            Program::Run(_) if !io::stdin().is_terminal() || !io::stdout().is_terminal() => {
                Err(failure(1)(Error("this view needs a terminal".into())))
            }
            Program::Run(run) => {
                let mut console = Console::open(size).map_err(lost)?;
                run(&mut console).map_err(failure(1))
            }
        }
    });
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(Failure { code, text }) => {
            eprintln!("{text}");
            ExitCode::from(code)
        }
    }
}

/// Every layer of a sprite sheet with its evidence and the reviewed role of each cell. Read-only.
#[derive(Debug, Parser)]
#[command(name = "source_layer_contract_viewer")]
pub struct ContractArgs {
    /// Sheet to open first: its name, or the path of an .xp file
    #[arg(default_value = "", hide_default_value = true)]
    pub stem: String,
    /// Folder of the .xp files
    #[arg(long, value_name = "DIR")]
    pub sprites: Option<PathBuf>,
    /// Read the evidence from the JSON files in this folder instead of the packed data
    #[arg(long, value_name = "DIR")]
    pub sm: Option<PathBuf>,
    /// Folder of the cell contract [default: <SM>/upstream_xp_cell_contract]
    #[arg(long, value_name = "DIR", requires = "sm")]
    pub cell_contract: Option<PathBuf>,
    /// Read the contract of the custom sheets from this JSON file instead of the packed data
    #[arg(long, value_name = "FILE")]
    pub custom: Option<PathBuf>,
    /// Check proposed cell roles in a JSON file and show them
    #[arg(long, value_name = "FILE")]
    pub assignment: Option<PathBuf>,
    /// Show the layers of a microscope packet in a JSON file
    #[arg(long, value_name = "FILE")]
    pub group: Option<PathBuf>,
    /// Open this raw layer, e.g. attack-1001-L3
    #[arg(
        long,
        value_name = "KEY",
        default_value = "",
        hide_default_value = true
    )]
    pub source_key: String,
    /// Print one screen and exit
    #[arg(long)]
    pub once: bool,
    /// Start with the layers laid over each other
    #[arg(long)]
    pub stack: bool,
    /// Start without highlighting the current layer
    #[arg(long)]
    pub unhighlighted: bool,
    /// Short contract and three frames of the animation
    #[arg(long)]
    pub compact: bool,
}

impl ContractArgs {
    fn sheets(&self, root: &Path) -> PathBuf {
        self.sprites
            .clone()
            .unwrap_or_else(|| root.join("assets/sprites"))
    }

    /// The contract the arguments name.
    pub fn contract(&self, root: &Path) -> Result<Contract> {
        let packed = || Contract::read(&data_file(CONTRACT_DATA));
        let mut contract = match &self.sm {
            None => packed()?,
            Some(maps) => {
                let cells = self
                    .cell_contract
                    .clone()
                    .unwrap_or(maps.join(CELL_CONTRACT));
                let contract = ledger::read(maps, &cells, None)?;
                Contract {
                    custom: packed()?.custom,
                    ..contract
                }
            }
        };
        if let Some(path) = &self.custom {
            contract.custom = ledger::read_custom(path, &self.sheets(root))?;
        }
        Ok(contract)
    }

    /// `columns` is the width for a screen that is printed.
    pub fn program(
        self,
        root: &Path,
        contract: Result<Contract>,
        columns: usize,
    ) -> std::result::Result<Program, Failure> {
        self.open(root, contract, columns)
            .map_err(|Error(text)| failure(2)(Error(format!("FAIL: {text}"))))
    }

    fn open(self, root: &Path, contract: Result<Contract>, columns: usize) -> Result<Program> {
        let contract = contract?;
        let sheets = self.sheets(root);
        let preview = self
            .assignment
            .map(|path| ledger::read_assignment(&path, &contract))
            .transpose()?;
        let source_key = match &preview {
            Some((key, _)) if !self.source_key.is_empty() && self.source_key != *key => {
                fail!("--source-key does not match --assignment");
            }
            Some((key, _)) => key.clone(),
            None => self.source_key,
        };
        let options = Options {
            sheet: self.stem,
            source_key,
            group: self.group.map(|path| Microscope::read(&path)).transpose()?,
            preview,
            stack: self.stack,
            compact: self.compact,
            unhighlighted: self.unhighlighted,
        };
        let mut viewer = Viewer::new(contract, root, &sheets, options)?;
        Ok(if self.once {
            Program::Print(viewer.screen(columns)? + "\n")
        } else {
            Program::Run(Box::new(move |terminal| viewer.run(terminal)))
        })
    }
}

/// Body regions of a sprite with their coordinates in the sheet. Without arguments it opens the
/// packed region map of player-1100. Read-only.
#[derive(Debug, Parser)]
#[command(name = "xp_uv_body_viewer")]
pub struct InspectorArgs {
    /// Folder of the .xp files; without a view it opens the browser for this folder
    #[arg(long, value_name = "DIR")]
    pub sprite_dir: Option<PathBuf>,
    /// Browse the raw layers of all sheets
    #[arg(long)]
    pub browse: bool,
    /// Print one screen of the packed region map and exit
    #[arg(long)]
    pub once: bool,
    /// Open the region map in this JSON file
    #[arg(long, value_name = "FILE")]
    pub anchor_review: Option<PathBuf>,
    /// Print one screen of the region map in this JSON file and exit
    #[arg(long, value_name = "FILE")]
    pub anchor_once: Option<PathBuf>,
    /// Blocked: this program changes nothing
    #[arg(long, value_name = "FILE")]
    pub anchor_batch: Option<PathBuf>,
    /// Belongs to --anchor-batch
    #[arg(long, value_name = "JSON")]
    pub batch_ops: Option<String>,
    /// Print the cells of one frame of this sheet as JSON; needs --layer
    #[arg(long, value_name = "SHEET")]
    pub sprite: Option<String>,
    /// Layer of the dump
    #[arg(long)]
    pub layer: Option<usize>,
    /// Animation of the dump, from 0
    #[arg(long, default_value_t = 0)]
    pub anim: usize,
    /// Frame of the animation, from 0
    #[arg(long, default_value_t = 0)]
    pub frame: usize,
    /// Angle of the dump, from 0
    #[arg(long, default_value_t = 0)]
    pub angle: usize,
    /// First row of the dump
    #[arg(long)]
    pub row_lo: Option<usize>,
    /// Last row of the dump
    #[arg(long)]
    pub row_hi: Option<usize>,
    /// First column of the dump
    #[arg(long)]
    pub col_lo: Option<usize>,
    /// Last column of the dump
    #[arg(long)]
    pub col_hi: Option<usize>,
    /// Print the dump; the same as --sprite and --layer alone
    #[arg(long)]
    pub json: bool,
}

impl InspectorArgs {
    /// `columns` is the width for a view that is printed.
    pub fn program(self, root: &Path, columns: usize) -> std::result::Result<Program, Failure> {
        let sheets = self
            .sprite_dir
            .clone()
            .unwrap_or_else(|| root.join("assets/sprites"));
        if self.anchor_batch.is_some() {
            let text = "anchor batch blocked: standalone UV/body inspector is read-only";
            return Err(failure(2)(Error(text.into())));
        }
        if self.json || self.sprite.is_some() || self.layer.is_some() {
            return self.dump(&sheets).map(Program::Print).map_err(failure(1));
        }
        let once = self.once || self.anchor_once.is_some();
        let path = self.anchor_once.or(self.anchor_review);
        if path.is_none() && !once && (self.browse || self.sprite_dir.is_some()) {
            let root = root.to_path_buf();
            return Ok(Program::Run(Box::new(move |terminal| {
                Browser::run(&sheets, &root, terminal)
            })));
        }
        let data = match &path {
            Some(path) if !path.is_file() => {
                let text = format!("anchor file not found: {}", path.display());
                return Err(failure(1)(Error(text)));
            }
            Some(path) => UvData::from_json(path).map_err(failure(2))?,
            None => UvData::read(&data_file(INSPECTOR_DATA)).map_err(failure(1))?,
        };
        let files = Files {
            data,
            path: path.as_deref(),
            sheets: &sheets,
            root,
        };
        let mut inspector = Inspector::open(&files, once).map_err(failure(1))?;
        Ok(if once {
            Program::Print(inspector.picture(columns) + "\n")
        } else {
            Program::Run(Box::new(move |terminal| inspector.run(terminal)))
        })
    }

    fn dump(&self, sheets: &Path) -> Result<String> {
        let Some(sprite) = &self.sprite else {
            fail!("dump mode requires --sprite");
        };
        let Some(layer) = self.layer else {
            fail!("dump mode requires --layer");
        };
        let request = DumpRequest {
            layer,
            animation: self.anim,
            frame: self.frame,
            angle: self.angle,
            bounds: [self.row_lo, self.row_hi, self.col_lo, self.col_hi],
        };
        Ok(dump(&find_asset(sprite, sheets)?, request)? + "\n")
    }
}
