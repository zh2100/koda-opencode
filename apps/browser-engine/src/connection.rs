use super::*;

/// Accepts the app's connections on a thread of its own (the last one is the app) and starts
/// reading each at once, so its first messages wait in the queue while CEF starts.
pub(super) fn accept_connections(
    listener: UnixListener,
    events: Sender<Event>,
    previews: Arc<preview::PreviewRegistry>,
) {
    std::thread::Builder::new()
        .name("engine-sock-accept".into())
        .spawn(move || {
            for (id, stream) in (1u64..).zip(listener.incoming()) {
                let Ok(stream) = stream else { continue };
                let Ok(writer) = stream.try_clone() else { continue };
                if events.send(Event::Connected { id, writer }).is_err() {
                    break;
                }
                read_messages(id, stream, events.clone(), Arc::clone(&previews));
            }
        })
        .expect("spawn engine-sock-accept");
}

/// Reads connection `id`'s messages on a thread of its own until it closes.
/// Routes preview data frames (`PreviewResponse{Head,Chunk,End}`) directly into `previews` so
/// streaming preview bytes NEVER enter the lossless control `events` channel.
fn read_messages(id: u64, stream: UnixStream, events: Sender<Event>, previews: Arc<preview::PreviewRegistry>) {
    let _ = std::thread::Builder::new().name("engine-sock-rx".into()).spawn(move || {
        // Hard cap on one NDJSON command line from the host (32 MiB accommodates large cookie
        // import batches and base64 preview chunks while stopping unbounded allocation).
        const MAX_WIRE_LINE_BYTES: usize = 32 * 1024 * 1024;
        let mut reader = BufReader::new(stream);
        let mut buf: Vec<u8> = Vec::new();
        'outer: loop {
            buf.clear();
            let mut oversized = false;
            loop {
                let Ok(avail) = reader.fill_buf() else { break 'outer };
                if avail.is_empty() {
                    if buf.is_empty() {
                        break 'outer;
                    }
                    break;
                }
                if let Some(pos) = avail.iter().position(|&b| b == b'\n') {
                    if !oversized && buf.len() + pos <= MAX_WIRE_LINE_BYTES {
                        buf.extend_from_slice(&avail[..pos]);
                    } else {
                        oversized = true;
                    }
                    reader.consume(pos + 1);
                    break;
                }
                let n = avail.len();
                if !oversized && buf.len() + n <= MAX_WIRE_LINE_BYTES {
                    buf.extend_from_slice(avail);
                } else {
                    oversized = true;
                    buf.clear();
                }
                reader.consume(n);
            }
            if oversized || buf.is_empty() {
                continue;
            }
            let Ok(line) = std::str::from_utf8(&buf) else { continue };
            if line.trim().is_empty() {
                continue;
            }
            let Ok(msg) = serde_json::from_str::<HostMsg>(line) else { continue };
            match msg {
                HostMsg::PreviewResponseHead { req_id, ok, status, mime, content_length, content_range } => {
                    previews.deliver_head(req_id, ok, status, &mime, content_length, content_range);
                }
                HostMsg::PreviewResponseChunk { req_id, data_b64 } => {
                    previews.deliver_chunk(req_id, &data_b64);
                }
                HostMsg::PreviewResponseEnd { req_id, ok } => {
                    previews.deliver_end(req_id, ok);
                }
                other => {
                    if events.send(Event::Host(Box::new(other))).is_err() {
                        return;
                    }
                }
            }
        }
        let _ = events.send(Event::Disconnected { id });
    });
}
