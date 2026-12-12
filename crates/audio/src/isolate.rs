//! Detach the HFP call stream from the PC's own speakers and microphone.
//!
//! WirePlumber links the SCO nodes to the default ALSA devices, so the other
//! party's voice plays out of the laptop and the laptop microphone feeds the
//! call. When the browser already carries the audio, that creates a feedback
//! loop (and mixes room noise into the call), which sounds like a noisy hall.
//!
//! `phone audio` removes those links while a call is active and re-checks
//! periodically in case WirePlumber restores them.

use anyhow::{Context, Result};
use tokio::process::Command;

/// Remove links between the SCO nodes and local ALSA devices.
///
/// Returns how many links were removed.
pub async fn detach_local_audio(capture: &str, playback: &str) -> Result<usize> {
    let output = Command::new("pw-link")
        .arg("-l")
        .output()
        .await
        .context("failed to run `pw-link -l`; is PipeWire running?")?;
    if !output.status.success() {
        anyhow::bail!(
            "`pw-link -l` failed: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        );
    }
    let text = String::from_utf8_lossy(&output.stdout);
    let edges = parse_links(&text);

    let mut removed = 0;
    for (out, input) in edges {
        let touches_call = is_node(&out, capture)
            || is_node(&input, capture)
            || is_node(&out, playback)
            || is_node(&input, playback);
        let touches_local = out.starts_with("alsa_") || input.starts_with("alsa_");
        if !(touches_call && touches_local) {
            continue;
        }
        let status = Command::new("pw-link")
            .arg("-d")
            .arg(&out)
            .arg(&input)
            .status()
            .await
            .context("failed to run `pw-link -d`")?;
        if status.success() {
            removed += 1;
        }
    }
    Ok(removed)
}

fn is_node(port: &str, node: &str) -> bool {
    port.strip_prefix(node)
        .is_some_and(|rest| rest.starts_with(':'))
}

/// Parse `pw-link -l` into `(output, input)` pairs, without duplicates.
fn parse_links(text: &str) -> Vec<(String, String)> {
    let mut edges: Vec<(String, String)> = Vec::new();
    let mut current: Option<String> = None;

    for line in text.lines() {
        if line.trim().is_empty() {
            continue;
        }
        if !line.starts_with(' ') {
            current = Some(line.trim().to_string());
            continue;
        }
        let trimmed = line.trim();
        let Some(node) = current.as_deref() else {
            continue;
        };
        let (output, input) = if let Some(target) = trimmed.strip_prefix("|->") {
            (node.to_string(), target.trim().to_string())
        } else if let Some(source) = trimmed.strip_prefix("|<-") {
            (source.trim().to_string(), node.to_string())
        } else {
            continue;
        };
        if !edges.contains(&(output.clone(), input.clone())) {
            edges.push((output, input));
        }
    }
    edges
}

#[cfg(test)]
mod tests {
    use super::*;

    const DUMP: &str = "\
bluez_input.1.0:output_FL
  |-> alsa_output.pci.analog-stereo:playback_FL
  |-> pw-cat:input_FL
alsa_output.pci.analog-stereo:playback_FL
  |<- bluez_input.1.0:output_FL
alsa_input.pci.analog-stereo:capture_FL
  |-> bluez_output.1.1:input_FL
pw-cat:output_FL
  |-> bluez_output.1.1:input_FL
";

    #[test]
    fn parses_both_directions_without_duplicates() {
        let edges = parse_links(DUMP);
        assert!(edges.contains(&(
            "bluez_input.1.0:output_FL".to_string(),
            "alsa_output.pci.analog-stereo:playback_FL".to_string()
        )));
        assert!(edges.contains(&(
            "alsa_input.pci.analog-stereo:capture_FL".to_string(),
            "bluez_output.1.1:input_FL".to_string()
        )));
        let duplicates = edges
            .iter()
            .filter(|(out, input)| {
                out == "alsa_output.pci.analog-stereo:playback_FL"
                    && input == "bluez_input.1.0:output_FL"
            })
            .count();
        assert_eq!(duplicates, 0);
    }

    #[test]
    fn matches_node_port_prefixes() {
        assert!(is_node("bluez_input.1.0:output_FL", "bluez_input.1.0"));
        assert!(!is_node(
            "bluez_input.1.0.extra:output_FL",
            "bluez_input.1.0"
        ));
        assert!(!is_node("pw-cat:input_FL", "bluez_input.1.0"));
    }
}
