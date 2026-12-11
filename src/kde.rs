//! KDE Plasma (KWin) backend.
//!
//! KWin does not implement `wlr-gamma-control-unstable-v1`.  It does, however,
//! apply the `vcgt` (video card gamma table) tag of an output's ICC profile.
//! KScreen's `kscreen-doctor` can point an output at an ICC file, so we build a
//! profile containing the requested ramp and install it there.  KScreen keeps
//! that configuration after we exit, so the applied profile is tracked in a
//! small state file and `--reset` puts the original profile back.

use std::borrow::Cow;
use std::fs;
use std::path::PathBuf;
use std::process::Command;

use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};

use crate::gamma::{fill_table, Params};
use crate::icc;

const COMMAND: &str = "kscreen-doctor";
const STATE_FILE: &str = "state.json";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
enum Source {
    #[serde(rename = "sRGB")]
    Srgb,
    #[serde(rename = "ICC")]
    Icc,
    #[serde(rename = "EDID")]
    Edid,
}

#[derive(Debug)]
struct KsOutput {
    name: String,
    enabled: bool,
    connected: bool,
    icc_capable: bool,
    icc: Option<String>,
    source: Source,
}

struct OutputState {
    name: String,
    enabled: bool,
    connected: bool,
    icc_capable: bool,
    original_source: Source,
    original_icc: Option<String>,
    derived: Option<String>,
}

#[derive(Default, Serialize, Deserialize)]
struct Persisted {
    #[serde(default)]
    outputs: Vec<PersistedOutput>,
}

#[derive(Clone, Serialize, Deserialize)]
struct PersistedOutput {
    name: String,
    source: Source,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    icc: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    derived: Option<String>,
}

pub struct KdeState {
    command: String,
    dir: PathBuf,
    outputs: Vec<OutputState>,
    applied: bool,
    seq: u32,
}

impl KdeState {
    pub fn connect() -> Result<Self> {
        Self::connect_with(COMMAND)
    }

    fn connect_with(command: &str) -> Result<Self> {
        let current = query(command)?;
        let dir = data_dir();
        let persisted = load_state(&dir);
        let mut outputs = Vec::with_capacity(current.len());
        let mut applied = false;

        for output in current {
            let saved = persisted
                .outputs
                .iter()
                .find(|saved| saved.name == output.name);
            let owned = saved
                .and_then(|saved| saved.derived.as_deref())
                .filter(|derived| {
                    output.source == Source::Icc && output.icc.as_deref() == Some(derived)
                });

            let (original_source, original_icc, derived) = match (saved, owned) {
                (Some(saved), Some(derived)) => {
                    applied = true;
                    (saved.source, saved.icc.clone(), Some(derived.to_owned()))
                }
                (saved, _) => {
                    // A profile we wrote earlier is no longer in use; drop it.
                    if let Some(old) = saved.and_then(|saved| saved.derived.as_deref()) {
                        let _ = fs::remove_file(old);
                    }
                    (output.source, output.icc.clone(), None)
                }
            };

            outputs.push(OutputState {
                name: output.name,
                enabled: output.enabled,
                connected: output.connected,
                icc_capable: output.icc_capable,
                original_source,
                original_icc,
                derived,
            });
        }

        // Outputs that disappeared since the last run cannot be restored
        // through KScreen any more.  Remove the profiles we generated for them.
        for saved in &persisted.outputs {
            if !outputs.iter().any(|output| output.name == saved.name)
                && let Some(derived) = &saved.derived
            {
                let _ = fs::remove_file(derived);
            }
        }

        Ok(Self {
            command: command.to_owned(),
            dir,
            outputs,
            applied,
            seq: 0,
        })
    }

    pub fn apply(&mut self, params: &Params) -> Result<()> {
        if *params == Params::default() {
            return if self.applied { self.restore() } else { Ok(()) };
        }

        let targets: Vec<usize> = self
            .outputs
            .iter()
            .enumerate()
            .filter(|(_, output)| output.enabled && output.connected && output.icc_capable)
            .map(|(index, _)| index)
            .collect();
        if targets.is_empty() {
            bail!("no connected KDE Plasma output supports ICC profiles");
        }

        fs::create_dir_all(&self.dir)
            .with_context(|| format!("cannot create {}", self.dir.display()))?;

        let mut table = [0u16; 768];
        fill_table(&mut table, 256, params);

        let mut arguments = Vec::with_capacity(targets.len() * 2);
        let mut created: Vec<(usize, PathBuf)> = Vec::with_capacity(targets.len());
        let result = (|| -> Result<()> {
            for &index in &targets {
                let output = &self.outputs[index];
                let base = match (output.original_source, output.original_icc.as_deref()) {
                    (Source::Icc, Some(path)) => match fs::read(path) {
                        Ok(bytes) if icc::is_usable(&bytes) => Cow::Owned(bytes),
                        Ok(_) => {
                            eprintln!(
                                "wl-gammactl-rust: {path} is not a usable display profile; using sRGB"
                            );
                            Cow::Borrowed(icc::SRGB)
                        }
                        Err(error) => {
                            eprintln!(
                                "wl-gammactl-rust: cannot read {path}: {error}; using sRGB"
                            );
                            Cow::Borrowed(icc::SRGB)
                        }
                    },
                    _ => Cow::Borrowed(icc::SRGB),
                };
                let profile = icc::render(&base, &table)?;
                let file = self.dir.join(format!(
                    "{}-{}-{}.icc",
                    sanitize(&output.name),
                    std::process::id(),
                    self.seq
                ));
                self.seq = self.seq.wrapping_add(1);
                fs::write(&file, profile)
                    .with_context(|| format!("cannot write {}", file.display()))?;
                let path = file.to_string_lossy();
                arguments.push(format!("output.{}.iccprofile.{}", output.name, path));
                arguments.push(format!("output.{}.colorProfileSource.ICC", output.name));
                created.push((index, file));
            }
            Ok(())
        })();

        if let Err(error) = result {
            for (_, file) in &created {
                let _ = fs::remove_file(file);
            }
            return Err(error);
        }

        if let Err(error) = run(&self.command, &arguments)
            .and_then(|_| self.verify_applied(&created))
        {
            for (_, file) in &created {
                let _ = fs::remove_file(file);
            }
            return Err(error);
        }

        for (index, file) in created {
            let path = file.to_string_lossy().into_owned();
            if let Some(old) = self.outputs[index].derived.replace(path)
                && old != file.to_string_lossy().as_ref()
            {
                let _ = fs::remove_file(old);
            }
        }
        self.applied = true;
        self.save_state()
    }

    pub fn restore(&mut self) -> Result<()> {
        if !self.applied {
            let _ = fs::remove_file(self.state_path());
            return Ok(());
        }

        let mut arguments = Vec::new();
        let mut restored: Vec<usize> = Vec::new();
        for (index, output) in self.outputs.iter().enumerate() {
            if output.derived.is_none() {
                continue;
            }
            arguments.push(format!(
                "output.{}.iccprofile.{}",
                output.name,
                output.original_icc.as_deref().unwrap_or("")
            ));
            match output.original_source {
                Source::Icc => {
                    arguments.push(format!("output.{}.colorProfileSource.ICC", output.name));
                }
                Source::Srgb => {
                    arguments.push(format!("output.{}.colorProfileSource.sRGB", output.name));
                }
                Source::Edid => {
                    arguments.push(format!("output.{}.colorProfileSource.EDID", output.name));
                }
            }
            restored.push(index);
        }

        if !arguments.is_empty() {
            run(&self.command, &arguments)?;
            let after = query(&self.command)?;
            for &index in &restored {
                let output = &self.outputs[index];
                let current = after
                    .iter()
                    .find(|current| current.name == output.name)
                    .with_context(|| format!("output {} disappeared", output.name))?;
                if current.source != output.original_source
                    || current.icc != output.original_icc
                {
                    bail!(
                        "KWin did not restore the color profile for {} (source: {:?}, profile: {:?})",
                        output.name,
                        current.source,
                        current.icc
                    );
                }
            }
        }

        for index in restored {
            if let Some(old) = self.outputs[index].derived.take() {
                let _ = fs::remove_file(old);
            }
        }
        self.applied = false;
        let _ = fs::remove_file(self.state_path());
        Ok(())
    }

    fn verify_applied(&self, created: &[(usize, PathBuf)]) -> Result<()> {
        let after = query(&self.command)?;
        for (index, file) in created {
            let output = &self.outputs[*index];
            let path = file.to_string_lossy();
            let current = after
                .iter()
                .find(|current| current.name == output.name)
                .with_context(|| format!("output {} disappeared", output.name))?;
            if current.source != Source::Icc || current.icc.as_deref() != Some(path.as_ref()) {
                bail!(
                    "KWin did not apply the ICC profile for {} (source: {:?}, profile: {:?})",
                    output.name,
                    current.source,
                    current.icc
                );
            }
        }
        Ok(())
    }

    fn state_path(&self) -> PathBuf {
        self.dir.join(STATE_FILE)
    }

    fn save_state(&self) -> Result<()> {
        let outputs: Vec<PersistedOutput> = self
            .outputs
            .iter()
            .filter(|output| output.derived.is_some())
            .map(|output| PersistedOutput {
                name: output.name.clone(),
                source: output.original_source,
                icc: output.original_icc.clone(),
                derived: output.derived.clone(),
            })
            .collect();
        if outputs.is_empty() {
            let _ = fs::remove_file(self.state_path());
            return Ok(());
        }
        fs::create_dir_all(&self.dir)
            .with_context(|| format!("cannot create {}", self.dir.display()))?;
        let contents =
            serde_json::to_vec_pretty(&Persisted { outputs }).context("cannot serialize state")?;
        let state = self.state_path();
        let temporary = state.with_extension("json.tmp");
        fs::write(&temporary, contents)
            .with_context(|| format!("cannot write {}", temporary.display()))?;
        fs::rename(&temporary, &state)
            .with_context(|| format!("cannot write {}", state.display()))?;
        Ok(())
    }
}

fn run(command: &str, arguments: &[String]) -> Result<()> {
    let output = Command::new(command)
        .args(arguments)
        .output()
        .with_context(|| {
            format!("failed to run `{command}` (KDE Plasma support needs libkscreen's kscreen-doctor)")
        })?;
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    if !output.status.success() {
        bail!(
            "`{command}` failed ({}): {}{}",
            output.status,
            stdout.trim(),
            stderr.trim()
        );
    }
    if stdout.contains("applying config failed!") {
        bail!("`{command}`: {}", stdout.trim());
    }
    Ok(())
}

fn query(command: &str) -> Result<Vec<KsOutput>> {
    let output = Command::new(command)
        .arg("-o")
        .output()
        .with_context(|| {
            format!("failed to run `{command}` (KDE Plasma support needs libkscreen's kscreen-doctor)")
        })?;
    if !output.status.success() {
        bail!(
            "`{command} -o` failed ({}): {}",
            output.status,
            String::from_utf8_lossy(&output.stderr).trim()
        );
    }
    let text = String::from_utf8_lossy(&output.stdout);
    let outputs = parse_outputs(&text);
    if outputs.is_empty() {
        bail!("`{command} -o` reported no outputs");
    }
    Ok(outputs)
}

fn parse_outputs(text: &str) -> Vec<KsOutput> {
    let mut outputs = Vec::new();
    let mut current: Option<KsOutput> = None;

    for raw in text.lines() {
        let line = strip_ansi(raw);
        if let Some(rest) = line.strip_prefix("Output: ") {
            if let Some(output) = current.take() {
                outputs.push(output);
            }
            let mut fields = rest.split_whitespace();
            let _id = fields.next();
            let name = fields.next().unwrap_or_default().to_owned();
            current = Some(KsOutput {
                name,
                enabled: true,
                connected: false,
                icc_capable: false,
                icc: None,
                source: Source::Srgb,
            });
            continue;
        }
        let Some(output) = current.as_mut() else {
            continue;
        };
        let line = line.trim();
        match line {
            "enabled" => output.enabled = true,
            "disabled" => output.enabled = false,
            "connected" => output.connected = true,
            "disconnected" => output.connected = false,
            _ => {
                if let Some(value) = line.strip_prefix("ICC profile: ") {
                    match value {
                        "incapable" => output.icc_capable = false,
                        "none" => {
                            output.icc_capable = true;
                            output.icc = None;
                        }
                        path => {
                            output.icc_capable = true;
                            output.icc = Some(path.to_owned());
                        }
                    }
                } else if let Some(value) = line.strip_prefix("Color profile source: ") {
                    output.source = match value {
                        "ICC" => Source::Icc,
                        "EDID" => Source::Edid,
                        _ => Source::Srgb,
                    };
                }
            }
        }
    }
    if let Some(output) = current {
        outputs.push(output);
    }
    outputs
}

fn strip_ansi(line: &str) -> String {
    let mut result = String::with_capacity(line.len());
    let mut chars = line.chars().peekable();
    while let Some(character) = chars.next() {
        if character == '\x1b' && chars.peek() == Some(&'[') {
            chars.next();
            for next in chars.by_ref() {
                if next.is_ascii_alphabetic() {
                    break;
                }
            }
        } else {
            result.push(character);
        }
    }
    result
}

fn sanitize(name: &str) -> String {
    name.chars()
        .map(|character| {
            if character.is_ascii_alphanumeric() || matches!(character, '.' | '_' | '-') {
                character
            } else {
                '_'
            }
        })
        .collect()
}

fn data_dir() -> PathBuf {
    if let Some(path) = std::env::var_os("XDG_DATA_HOME")
        && !path.is_empty()
    {
        return PathBuf::from(path).join("wl-gammactl-rust");
    }
    if let Some(home) = std::env::var_os("HOME")
        && !home.is_empty()
    {
        return PathBuf::from(home).join(".local/share/wl-gammactl-rust");
    }
    std::env::temp_dir().join("wl-gammactl-rust")
}

fn load_state(dir: &std::path::Path) -> Persisted {
    let path = dir.join(STATE_FILE);
    let Ok(contents) = fs::read(&path) else {
        return Persisted::default();
    };
    serde_json::from_slice(&contents).unwrap_or_else(|error| {
        eprintln!(
            "wl-gammactl-rust: ignoring unreadable state file {}: {error}",
            path.display()
        );
        Persisted::default()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = concat!(
        "\x1b[01;32mOutput: \x1b[0;0m1 eDP-1 7b82332e-e6ba-403d-9ab3-cebae81f1b7a\n",
        "\t\x1b[01;32menabled\x1b[0;0m\n",
        "\t\x1b[01;32mconnected\x1b[0;0m\n",
        "\t\x1b[01;33mICC profile: \x1b[0;0m/tmp/foo.icc\n",
        "\t\x1b[01;33mColor profile source: \x1b[0;0mICC\n",
        "\x1b[01;32mOutput: \x1b[0;0m2 HDMI-A-1 uuid\n",
        "\t\x1b[01;31mdisabled\x1b[0;0m\n",
        "\t\x1b[01;31mdisconnected\x1b[0;0m\n",
        "\t\x1b[01;33mICC profile: \x1b[0;0mincapable\n",
        "\t\x1b[01;33mColor profile source: \x1b[0;0mincapable\n",
    );

    #[test]
    fn parses_colored_output_listing() {
        let outputs = parse_outputs(SAMPLE);
        assert_eq!(outputs.len(), 2);
        assert_eq!(outputs[0].name, "eDP-1");
        assert!(outputs[0].enabled && outputs[0].connected && outputs[0].icc_capable);
        assert_eq!(outputs[0].source, Source::Icc);
        assert_eq!(outputs[0].icc.as_deref(), Some("/tmp/foo.icc"));
        assert_eq!(outputs[1].name, "HDMI-A-1");
        assert!(!outputs[1].enabled && !outputs[1].connected && !outputs[1].icc_capable);
    }

    #[test]
    fn strips_ansi_sequences() {
        assert_eq!(strip_ansi("\x1b[01;32menabled\x1b[0;0m"), "enabled");
        assert_eq!(strip_ansi("plain"), "plain");
    }

    #[test]
    fn state_round_trips() {
        let state = Persisted {
            outputs: vec![PersistedOutput {
                name: "eDP-1".into(),
                source: Source::Edid,
                icc: None,
                derived: Some("/tmp/a.icc".into()),
            }],
        };
        let json = serde_json::to_vec(&state).unwrap();
        let back: Persisted = serde_json::from_slice(&json).unwrap();
        assert_eq!(back.outputs.len(), 1);
        assert_eq!(back.outputs[0].source, Source::Edid);
    }
}
