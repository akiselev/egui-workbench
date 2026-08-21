use crate::OutputChannelId;
use indexmap::IndexMap;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct OutputLine {
    pub timestamp_ms: u64,
    pub text: String,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct OutputChannel {
    pub name: String,
    pub lines: Vec<OutputLine>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct OutputChannels {
    channels: IndexMap<OutputChannelId, OutputChannel>,
    max_lines_per_channel: usize,
}

impl OutputChannels {
    #[must_use]
    pub fn new(max_lines_per_channel: usize) -> Self {
        Self {
            channels: IndexMap::new(),
            max_lines_per_channel,
        }
    }

    pub fn write(
        &mut self,
        channel: impl Into<OutputChannelId>,
        name: impl Into<String>,
        text: impl Into<String>,
    ) {
        let id = channel.into();
        let channel = self.channels.entry(id).or_insert_with(|| OutputChannel {
            name: name.into(),
            lines: Vec::new(),
        });
        let timestamp_ms = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX));
        channel.lines.push(OutputLine {
            timestamp_ms,
            text: text.into(),
        });
        let max = if self.max_lines_per_channel == 0 {
            10_000
        } else {
            self.max_lines_per_channel
        };
        if channel.lines.len() > max {
            channel.lines.drain(0..channel.lines.len() - max);
        }
    }

    pub fn channels(&self) -> impl Iterator<Item = (&OutputChannelId, &OutputChannel)> {
        self.channels.iter()
    }
}
