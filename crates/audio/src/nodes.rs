//! Finding the PipeWire nodes that carry HFP call audio.

use anyhow::{bail, Context, Result};
use serde_json::Value;

/// PipeWire nodes used for one call.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NodeSelection {
    /// Source node to record from (the phone's microphone).
    pub capture: String,
    /// Sink node to play into (the phone's earpiece/speaker path).
    pub playback: String,
}

/// Whether a node carries audio towards us (capture) or towards the phone.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Direction {
    Capture,
    Playback,
}

/// Find the HFP SCO nodes, or use the explicitly provided node names.
pub async fn discover(capture: Option<&str>, playback: Option<&str>) -> Result<NodeSelection> {
    if let (Some(capture), Some(playback)) = (capture, playback) {
        return Ok(NodeSelection {
            capture: capture.to_string(),
            playback: playback.to_string(),
        });
    }

    let output = tokio::process::Command::new("pw-dump")
        .output()
        .await
        .context("failed to run `pw-dump`; is PipeWire installed and running?")?;
    if !output.status.success() {
        bail!(
            "`pw-dump` failed: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        );
    }
    let dump: Value =
        serde_json::from_slice(&output.stdout).context("failed to parse `pw-dump` output")?;
    select_from_dump(&dump, capture, playback)
}

/// Pick the HFP source and sink from `pw-dump` output.
///
/// Explicit `capture`/`playback` values win, which is useful when more than one
/// Bluetooth phone is connected or the node names are unexpected.
pub fn select_from_dump(
    dump: &Value,
    capture: Option<&str>,
    playback: Option<&str>,
) -> Result<NodeSelection> {
    let objects = dump
        .as_array()
        .context("`pw-dump` did not return a JSON array")?;

    let mut auto_capture = None;
    let mut auto_playback = None;
    let mut capture_priority = 0u8;
    let mut playback_priority = 0u8;
    let mut seen = Vec::new();

    for object in objects {
        let Some(props) = object
            .get("info")
            .and_then(|info| info.get("props"))
            .and_then(Value::as_object)
        else {
            continue;
        };
        let name = props.get("node.name").and_then(Value::as_str).unwrap_or("");
        let class = props
            .get("media.class")
            .and_then(Value::as_str)
            .unwrap_or("");
        let profile = props
            .get("api.bluez5.profile")
            .and_then(Value::as_str)
            .unwrap_or("");

        if is_bluetooth_audio(name, class, profile) {
            seen.push(format!("{name} [{class}]"));
        }

        let Some(priority) = node_priority(name, profile) else {
            continue;
        };
        match node_direction(name, class) {
            Some(Direction::Capture) if priority > capture_priority => {
                auto_capture = Some(name.to_string());
                capture_priority = priority;
            }
            Some(Direction::Playback) if priority > playback_priority => {
                auto_playback = Some(name.to_string());
                playback_priority = priority;
            }
            _ => {}
        }
    }

    let hint = if seen.is_empty() {
        "no Bluetooth audio nodes are present".to_string()
    } else {
        format!("Bluetooth audio nodes: {}", seen.join(", "))
    };

    let capture = match capture {
        Some(node) => node.to_string(),
        None => auto_capture.context(format!(
            "no HFP call audio source found; start `phoned --backend hfp --audio` \
             and keep a call active ({hint})"
        ))?,
    };
    let playback = match playback {
        Some(node) => node.to_string(),
        None => auto_playback.context(format!(
            "no HFP call audio sink found; start `phoned --backend hfp --audio` \
             and keep a call active ({hint})"
        ))?,
    };

    Ok(NodeSelection { capture, playback })
}

/// Whether a node belongs to the Bluetooth audio device at all.
fn is_bluetooth_audio(name: &str, class: &str, profile: &str) -> bool {
    let name = name.to_ascii_lowercase();
    let class = class.to_ascii_lowercase();
    let profile = profile.to_ascii_lowercase();
    name.contains("bluez")
        || name.contains("headset")
        || name.contains("hfp")
        || name.contains("sco")
        || profile.contains("headset")
        || profile.contains("hfp")
        || class.contains("bluez")
}

/// Rank how likely a node is to be the HFP call stream.
///
/// HFP SCO nodes normally use `bluez_input` / `bluez_output` names. Some
/// stacks add `headset-audio-gateway`, while A2DP nodes also use the
/// `bluez_input` / `bluez_output` prefixes, so those get a lower priority.
fn node_priority(name: &str, profile: &str) -> Option<u8> {
    let name = name.to_ascii_lowercase();
    let profile = profile.to_ascii_lowercase();
    if name.contains("headset-audio-gateway") || profile.contains("headset-audio-gateway") {
        Some(4)
    } else if name.contains("hfp") || name.contains("sco") || profile.contains("hfp") {
        Some(3)
    } else if name.contains("bluez_input") || name.contains("bluez_output") {
        Some(2)
    } else {
        None
    }
}

/// Decide whether a node is a capture source or a playback sink.
///
/// The `bluez_input` / `bluez_output` prefix is authoritative. WirePlumber
/// creates `bluez_input` nodes for the SCO source and `bluez_output` nodes for
/// the SCO sink, while `media.class` can be either `Audio/Source`/`Audio/Sink`
/// (loopback nodes) or `Stream/Output/Audio`/`Stream/Input/Audio` (raw SCO
/// streams). When the name is not one of those, fall back to the media class.
fn node_direction(name: &str, class: &str) -> Option<Direction> {
    let name = name.to_ascii_lowercase();
    if name.contains("bluez_input") {
        return Some(Direction::Capture);
    }
    if name.contains("bluez_output") {
        return Some(Direction::Playback);
    }
    match class {
        "Audio/Source" | "Audio/Source/Virtual" | "Stream/Output/Audio" => Some(Direction::Capture),
        "Audio/Sink" | "Audio/Sink/Virtual" | "Stream/Input/Audio" => Some(Direction::Playback),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn dump() -> Value {
        json!([
            {
                "info": {
                    "props": {
                        "node.name": "bluez_input.AA_BB_CC_DD_EE_FF.headset-audio-gateway",
                        "media.class": "Stream/Output/Audio",
                        "api.bluez5.profile": "headset-audio-gateway"
                    }
                }
            },
            {
                "info": {
                    "props": {
                        "node.name": "bluez_output.AA_BB_CC_DD_EE_FF.headset-audio-gateway",
                        "media.class": "Stream/Input/Audio",
                        "api.bluez5.profile": "headset-audio-gateway"
                    }
                }
            },
            {
                "info": {
                    "props": {
                        "node.name": "bluez_input.AA_BB_CC_DD_EE_FF.a2dp-source",
                        "media.class": "Stream/Output/Audio",
                        "api.bluez5.profile": "a2dp-source"
                    }
                }
            },
            {
                "info": {
                    "props": {
                        "node.name": "bluez_output.AA_BB_CC_DD_EE_FF.a2dp-sink",
                        "media.class": "Stream/Input/Audio",
                        "api.bluez5.profile": "a2dp-sink"
                    }
                }
            },
            {
                "info": {
                    "props": {
                        "node.name": "alsa_output.pci-0000_00_03.0.analog-stereo",
                        "media.class": "Audio/Sink"
                    }
                }
            }
        ])
    }

    #[test]
    fn picks_hfp_source_and_sink() {
        let nodes = select_from_dump(&dump(), None, None).unwrap();
        assert_eq!(
            nodes.capture,
            "bluez_input.AA_BB_CC_DD_EE_FF.headset-audio-gateway"
        );
        assert_eq!(
            nodes.playback,
            "bluez_output.AA_BB_CC_DD_EE_FF.headset-audio-gateway"
        );
    }

    #[test]
    fn picks_numbered_sco_nodes() {
        let dump = json!([
            {
                "info": {
                    "props": {
                        "node.name": "bluez_input.AA_BB_CC_DD_EE_FF.0",
                        "media.class": "Stream/Output/Audio"
                    }
                }
            },
            {
                "info": {
                    "props": {
                        "node.name": "bluez_output.AA_BB_CC_DD_EE_FF.1",
                        "media.class": "Stream/Input/Audio"
                    }
                }
            }
        ]);
        let nodes = select_from_dump(&dump, None, None).unwrap();
        assert_eq!(nodes.capture, "bluez_input.AA_BB_CC_DD_EE_FF.0");
        assert_eq!(nodes.playback, "bluez_output.AA_BB_CC_DD_EE_FF.1");
    }

    #[test]
    fn accepts_source_and_sink_classes() {
        let dump = json!([
            {
                "info": {
                    "props": {
                        "node.name": "bluez_input.1.headset-audio-gateway",
                        "media.class": "Audio/Source"
                    }
                }
            },
            {
                "info": {
                    "props": {
                        "node.name": "bluez_output.1.headset-audio-gateway",
                        "media.class": "Audio/Sink"
                    }
                }
            }
        ]);
        let nodes = select_from_dump(&dump, None, None).unwrap();
        assert_eq!(nodes.capture, "bluez_input.1.headset-audio-gateway");
        assert_eq!(nodes.playback, "bluez_output.1.headset-audio-gateway");
    }

    #[test]
    fn name_beats_a_conflicting_class() {
        let dump = json!([
            {
                "info": {
                    "props": {
                        "node.name": "bluez_input.1",
                        "media.class": "Stream/Input/Audio"
                    }
                }
            },
            {
                "info": {
                    "props": {
                        "node.name": "bluez_output.1",
                        "media.class": "Stream/Output/Audio"
                    }
                }
            }
        ]);
        let nodes = select_from_dump(&dump, None, None).unwrap();
        assert_eq!(nodes.capture, "bluez_input.1");
        assert_eq!(nodes.playback, "bluez_output.1");
    }

    #[test]
    fn falls_back_to_classes_without_a_bluez_name() {
        let dump = json!([
            {
                "info": {
                    "props": {
                        "node.name": "some-hfp-source",
                        "media.class": "Audio/Source"
                    }
                }
            },
            {
                "info": {
                    "props": {
                        "node.name": "some-hfp-sink",
                        "media.class": "Audio/Sink"
                    }
                }
            }
        ]);
        let nodes = select_from_dump(&dump, None, None).unwrap();
        assert_eq!(nodes.capture, "some-hfp-source");
        assert_eq!(nodes.playback, "some-hfp-sink");
    }

    #[test]
    fn explicit_nodes_win() {
        let nodes = select_from_dump(&dump(), Some("in"), Some("out")).unwrap();
        assert_eq!(nodes.capture, "in");
        assert_eq!(nodes.playback, "out");
    }

    #[test]
    fn reports_missing_source() {
        let error = select_from_dump(&json!([]), None, None).unwrap_err();
        assert!(error.to_string().contains("source"), "{error}");
        assert!(
            error.to_string().contains("no Bluetooth audio nodes"),
            "{error}"
        );
    }

    #[test]
    fn lists_bluetooth_nodes_when_auto_detection_fails() {
        let dump = json!([
            {
                "info": {
                    "props": {
                        "node.name": "bluez_input.1.something",
                        "media.class": "Audio/Source"
                    }
                }
            }
        ]);
        let error = select_from_dump(&dump, None, None).unwrap_err();
        assert!(
            error
                .to_string()
                .contains("bluez_input.1.something [Audio/Source]"),
            "{error}"
        );
    }
}
