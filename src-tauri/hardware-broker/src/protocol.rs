use crate::gpu::{Control, GpuDevice, GpuFanControl, Pci};
use serde::{Deserialize, Serialize};
use std::io;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use uuid::Uuid;

const MAX_FRAME: usize = 8192;

#[derive(Clone, Debug, Deserialize, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase", tag = "kind", deny_unknown_fields)]
pub enum Target {
    Power {
        device: GpuDevice,
        control: Control,
    },
    Fan {
        device: GpuDevice,
        fan: u8,
        control: GpuFanControl,
    },
    Wmi {
        channel: String,
    },
}

impl Target {
    pub fn device(&self) -> Option<&GpuDevice> {
        match self {
            Self::Power { device, .. } | Self::Fan { device, .. } => Some(device),
            Self::Wmi { .. } => None,
        }
    }

    pub fn valid(&self) -> bool {
        self.device().is_none_or(GpuDevice::valid)
            && match self {
                Self::Power { device, control } => device.vendor == control.vendor(),
                Self::Fan { fan, .. } => *fan <= 15,
                Self::Wmi { channel } => mijia_plugin_contract::package::identifier(channel),
            }
    }
}

#[derive(Clone, Debug, Deserialize, Eq, Ord, PartialEq, PartialOrd, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Fan {
    pub device: GpuDevice,
    pub fan: u8,
}

impl Fan {
    pub fn name(&self) -> String {
        use crate::gpu::GpuVendor;
        let Pci {
            domain,
            bus,
            device,
            function,
        } = self.device.pci;
        let vendor = match self.device.vendor {
            GpuVendor::Nvidia => "nvidia",
            GpuVendor::Amd => "amd",
            GpuVendor::Any => "invalid",
        };
        format!(
            r"Local\MijiaGpuFan.{vendor}.{domain}.{bus}.{device}.{function}.{}",
            self.fan
        )
    }
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase", tag = "kind", deny_unknown_fields)]
pub enum Recovery {
    Arm { fan: Fan },
    Restore { fan: Fan },
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Request {
    pub sequence: u32,
    pub target: Target,
    pub value: serde_json::Value,
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Grant {
    pub digest: String,
    pub model: String,
    pub targets: Vec<Target>,
}

pub async fn read_package(wire: &mut (impl AsyncRead + Unpin)) -> io::Result<Vec<u8>> {
    let length = wire.read_u32_le().await? as usize;
    if !(1..=mijia_plugin_contract::package::MAX_ZIP).contains(&length) {
        return Err(io::ErrorKind::InvalidData.into());
    }
    let mut bytes = vec![0; length];
    wire.read_exact(&mut bytes).await?;
    Ok(bytes)
}

pub async fn write_package(wire: &mut (impl AsyncWrite + Unpin), bytes: &[u8]) -> io::Result<()> {
    if !(1..=mijia_plugin_contract::package::MAX_ZIP).contains(&bytes.len()) {
        return Err(io::ErrorKind::InvalidData.into());
    }
    wire.write_u32_le(bytes.len() as u32).await?;
    wire.write_all(bytes).await
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Reply {
    pub sequence: u32,
    pub accepted: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub value: Option<serde_json::Value>,
}

pub fn pipe_name(id: Uuid) -> String {
    format!(r"\\.\pipe\mijia-hardware-{id}")
}

pub async fn read<T: serde::de::DeserializeOwned>(
    wire: &mut (impl AsyncRead + Unpin),
) -> io::Result<T> {
    let length = wire.read_u32_le().await? as usize;
    if !(1..=MAX_FRAME).contains(&length) {
        return Err(io::ErrorKind::InvalidData.into());
    }
    let mut frame = vec![0; length];
    wire.read_exact(&mut frame).await?;
    serde_json::from_slice(&frame).map_err(io::Error::other)
}

pub async fn write<T: Serialize>(
    wire: &mut (impl AsyncWrite + Unpin),
    value: &T,
) -> io::Result<()> {
    let frame = serde_json::to_vec(value).map_err(io::Error::other)?;
    if frame.len() > MAX_FRAME {
        return Err(io::ErrorKind::InvalidData.into());
    }
    wire.write_u32_le(frame.len() as u32).await?;
    wire.write_all(&frame).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[tokio::test]
    async fn broker_frame_is_bounded_and_denies_unexpected_command_fields() {
        let (mut outgoing, mut incoming) = tokio::io::duplex(MAX_FRAME);
        outgoing.write_u32_le((MAX_FRAME + 1) as u32).await.unwrap();
        assert_eq!(
            read::<Request>(&mut incoming).await.err().unwrap().kind(),
            io::ErrorKind::InvalidData
        );
        let arbitrary = json!({"sequence":1,"operation":"ioctl","value":2});
        write(&mut outgoing, &arbitrary).await.unwrap();
        assert!(read::<Request>(&mut incoming).await.is_err());
        let wrong_unit = json!({"sequence":1,"target":{"pci":{"bus":1,"device":0,"function":0},"control":"powerLimitPercent"},"value":2});
        write(&mut outgoing, &wrong_unit).await.unwrap();
        assert!(read::<Request>(&mut incoming).await.is_err());
    }
}
