use serde::{Deserialize, Serialize};
use std::{
    fmt,
    io::{self, Read, Write},
};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use uuid::Uuid;
use zeroize::Zeroize;

pub(crate) const MAX_PROMPT_BYTES: usize = 8 * 1024;
pub(crate) const MAX_RESPONSE_BYTES: usize = 4 * 1024;
const MAX_REQUEST_LINE_BYTES: usize = MAX_PROMPT_BYTES + 2 * 1024;
const MAX_RESPONSE_LINE_BYTES: usize = MAX_RESPONSE_BYTES + 512;

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct AskpassRequest {
    pub session_id: Uuid,
    pub capability_token: String,
    pub tunnel_id: Uuid,
    pub source_pid: u32,
    pub prompt: String,
    pub askpass_mode: Option<String>,
}

#[derive(Clone, Deserialize, Serialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub(crate) enum AskpassResponse {
    Answer { value: String },
    Confirm { accepted: bool },
    Cancel,
}

impl fmt::Debug for AskpassResponse {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Answer { .. } => formatter
                .debug_struct("Answer")
                .field("value", &"[REDACTED]")
                .finish(),
            Self::Confirm { accepted } => formatter
                .debug_struct("Confirm")
                .field("accepted", accepted)
                .finish(),
            Self::Cancel => formatter.write_str("Cancel"),
        }
    }
}

impl Drop for AskpassResponse {
    fn drop(&mut self) {
        if let Self::Answer { value } = self {
            value.zeroize();
        }
    }
}

pub(crate) fn encode_request_line(request: &AskpassRequest) -> io::Result<Vec<u8>> {
    if request.prompt.len() > MAX_PROMPT_BYTES {
        return Err(invalid_data("AskPass prompt exceeds the protocol limit"));
    }
    encode_json_line(request, MAX_REQUEST_LINE_BYTES)
}

pub(crate) fn encode_response_line(response: &AskpassResponse) -> io::Result<Vec<u8>> {
    if matches!(
        response,
        AskpassResponse::Answer { value } if value.len() > MAX_RESPONSE_BYTES
    ) {
        return Err(invalid_data("AskPass response exceeds the protocol limit"));
    }
    encode_json_line(response, MAX_RESPONSE_LINE_BYTES)
}

pub(crate) fn write_request(writer: &mut impl Write, request: &AskpassRequest) -> io::Result<()> {
    writer.write_all(&encode_request_line(request)?)
}

pub(crate) fn write_response(
    writer: &mut impl Write,
    response: &AskpassResponse,
) -> io::Result<()> {
    writer.write_all(&encode_response_line(response)?)
}

pub(crate) fn read_request(reader: &mut impl Read) -> io::Result<AskpassRequest> {
    let request: AskpassRequest = decode_json_line(reader, MAX_REQUEST_LINE_BYTES)?;
    if request.prompt.len() > MAX_PROMPT_BYTES {
        return Err(invalid_data("AskPass prompt exceeds the protocol limit"));
    }
    Ok(request)
}

pub(crate) fn read_response(reader: &mut impl Read) -> io::Result<AskpassResponse> {
    let response: AskpassResponse = decode_json_line(reader, MAX_RESPONSE_LINE_BYTES)?;
    if matches!(
        &response,
        AskpassResponse::Answer { value } if value.len() > MAX_RESPONSE_BYTES
    ) {
        return Err(invalid_data("AskPass response exceeds the protocol limit"));
    }
    Ok(response)
}

pub(crate) async fn read_request_async(
    reader: &mut (impl AsyncRead + Unpin),
) -> io::Result<AskpassRequest> {
    let line = read_limited_line_async(reader, MAX_REQUEST_LINE_BYTES).await?;
    let request: AskpassRequest = serde_json::from_slice(&line).map_err(invalid_json)?;
    if request.prompt.len() > MAX_PROMPT_BYTES {
        return Err(invalid_data("AskPass prompt exceeds the protocol limit"));
    }
    Ok(request)
}

pub(crate) async fn write_response_async(
    writer: &mut (impl AsyncWrite + Unpin),
    response: &AskpassResponse,
) -> io::Result<()> {
    writer.write_all(&encode_response_line(response)?).await
}

fn encode_json_line(value: &impl Serialize, limit: usize) -> io::Result<Vec<u8>> {
    let mut encoded = serde_json::to_vec(value).map_err(invalid_json)?;
    if encoded.len() > limit {
        return Err(invalid_data("AskPass message exceeds the protocol limit"));
    }
    encoded.push(b'\n');
    Ok(encoded)
}

fn decode_json_line<T: for<'de> Deserialize<'de>>(
    reader: &mut impl Read,
    limit: usize,
) -> io::Result<T> {
    let line = read_limited_line(reader, limit)?;
    serde_json::from_slice(&line).map_err(invalid_json)
}

fn read_limited_line(reader: &mut impl Read, limit: usize) -> io::Result<Vec<u8>> {
    let mut line = Vec::with_capacity(256);
    let mut byte = [0_u8; 1];
    loop {
        let count = reader.read(&mut byte)?;
        if count == 0 {
            return Err(io::Error::new(
                io::ErrorKind::UnexpectedEof,
                "AskPass message ended before a newline",
            ));
        }
        if byte[0] == b'\n' {
            return Ok(line);
        }
        if line.len() == limit {
            return Err(invalid_data("AskPass message exceeds the protocol limit"));
        }
        line.push(byte[0]);
    }
}

async fn read_limited_line_async(
    reader: &mut (impl AsyncRead + Unpin),
    limit: usize,
) -> io::Result<Vec<u8>> {
    let mut line = Vec::with_capacity(256);
    let mut byte = [0_u8; 1];
    loop {
        let count = reader.read(&mut byte).await?;
        if count == 0 {
            return Err(io::Error::new(
                io::ErrorKind::UnexpectedEof,
                "AskPass message ended before a newline",
            ));
        }
        if byte[0] == b'\n' {
            return Ok(line);
        }
        if line.len() == limit {
            return Err(invalid_data("AskPass message exceeds the protocol limit"));
        }
        line.push(byte[0]);
    }
}

fn invalid_json(error: serde_json::Error) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, error)
}

fn invalid_data(message: &'static str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn request_with_prompt(prompt: String) -> AskpassRequest {
        AskpassRequest {
            session_id: Uuid::new_v4(),
            capability_token: "capability".into(),
            tunnel_id: Uuid::new_v4(),
            source_pid: 42,
            prompt,
            askpass_mode: None,
        }
    }

    #[test]
    fn rejects_prompts_larger_than_eight_kibibytes() {
        let request = request_with_prompt("x".repeat(MAX_PROMPT_BYTES + 1));
        assert!(encode_request_line(&request).is_err());
    }

    #[test]
    fn rejects_answers_larger_than_four_kibibytes() {
        let response = AskpassResponse::Answer {
            value: "secret".repeat(MAX_RESPONSE_BYTES),
        };
        assert!(encode_response_line(&response).is_err());
    }

    #[test]
    fn response_debug_never_contains_the_secret() {
        let response = AskpassResponse::Answer {
            value: "never-print-this".into(),
        };
        let rendered = format!("{response:?}");
        assert!(!rendered.contains("never-print-this"));
        assert!(rendered.contains("REDACTED"));
    }

    #[test]
    fn request_and_response_round_trip_as_newline_delimited_json() {
        let request = request_with_prompt("Password:".into());
        let request_bytes = encode_request_line(&request).unwrap();
        let mut request_wire = request_bytes.as_slice();
        let decoded_request = read_request(&mut request_wire).unwrap();
        assert_eq!(decoded_request.prompt, "Password:");

        let response = AskpassResponse::Confirm { accepted: true };
        let response_bytes = encode_response_line(&response).unwrap();
        let mut response_wire = response_bytes.as_slice();
        assert!(matches!(
            read_response(&mut response_wire).unwrap(),
            AskpassResponse::Confirm { accepted: true }
        ));
    }
}
