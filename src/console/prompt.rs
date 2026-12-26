use crate::app::App;
use crate::config::{MINE, RANDOM};
use crate::console::commands::COMMANDS;
use crate::console::style::{FAINT, TITLE, paint};
use crate::data::text::fold;
use rustyline::completion::Completer;
use rustyline::highlight::Highlighter;
use rustyline::hint::Hinter;
use rustyline::{Context, Helper, Result, Validator};
use std::borrow::Cow;
use std::collections::BTreeSet;
use std::sync::Arc;

pub const PROMPT: &str = "legends> ";

#[derive(Helper, Validator)]
pub struct Prompt(pub Arc<App>);

impl Completer for Prompt {
    type Candidate = String;

    fn complete(&self, line: &str, pos: usize, _: &Context<'_>) -> Result<(usize, Vec<String>)> {
        let typed = &line[..pos];
        let Some((word, rest)) = typed.split_once(' ') else {
            let names = COMMANDS.iter().filter(|c| c.name.starts_with(typed));
            return Ok((0, names.map(|c| format!("{} ", c.name)).collect()));
        };
        let start = word.len() + 1;
        let master = self.0.master();
        let names: BTreeSet<&str> = match word {
            "equipment" | "equip" => master.usable_gear().map(|g| g.name.as_str()).collect(),
            "max" | "zenkai" => master.playable().map(|c| c.name.as_str()).collect(),
            "bot" => {
                let teams = self.0.config.bots.teams.iter().map(|t| t.name.as_str());
                teams.chain([MINE, RANDOM]).collect()
            }
            "cc" | "zeny" | "tickets" => ["add ", "minus ", "set "].into(),
            _ => return Ok((start, Vec::new())),
        };
        let want = rest.to_lowercase();
        let found = names
            .into_iter()
            .filter(|n| fold(n).starts_with(&want) || n.starts_with(rest));
        Ok((start, found.map(String::from).collect()))
    }
}

impl Hinter for Prompt {
    type Hint = String;

    fn hint(&self, line: &str, pos: usize, _: &Context<'_>) -> Option<String> {
        let name = line.strip_suffix(' ').filter(|_| pos == line.len())?;
        COMMANDS
            .iter()
            .find(|c| c.name == name)
            .map(|c| c.args.into())
    }
}

impl Highlighter for Prompt {
    fn highlight_prompt<'b, 's: 'b, 'p: 'b>(&'s self, prompt: &'p str, _: bool) -> Cow<'b, str> {
        Cow::Owned(paint(TITLE, prompt))
    }

    fn highlight_hint<'h>(&self, hint: &'h str) -> Cow<'h, str> {
        Cow::Owned(paint(FAINT, hint))
    }
}
