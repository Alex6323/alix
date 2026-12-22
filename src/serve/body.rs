use std::{
    fs::File,
    future::Future,
    io::Read,
    pin::Pin,
    task::{Context, Poll},
    time::Duration,
};

use axum::body::{Body, Bytes, HttpBody};
use http_body::{Frame, SizeHint};
use tokio::task::JoinHandle;

pub(super) enum CappedBody {
    Bytes(Vec<u8>),
    Refused,
    Incomplete,
    Unread,
}

impl CappedBody {
    pub(super) fn refusal_status(&self) -> Option<u16> {
        match self {
            CappedBody::Refused => Some(413),
            CappedBody::Incomplete => Some(400),
            CappedBody::Bytes(_) | CappedBody::Unread => None,
        }
    }

    pub(super) fn bytes(&self) -> Option<&[u8]> {
        match self {
            CappedBody::Bytes(bytes) => Some(bytes),
            CappedBody::Refused | CappedBody::Incomplete | CappedBody::Unread => None,
        }
    }

    pub(super) fn into_bytes(self) -> Option<Vec<u8>> {
        match self {
            CappedBody::Bytes(bytes) => Some(bytes),
            CappedBody::Refused | CappedBody::Incomplete | CappedBody::Unread => None,
        }
    }
}

const DISCARD_BYTES: u64 = 128 * 1024 * 1024;
const DISCARD_TIME: Duration = Duration::from_secs(30);

pub(super) async fn collect_capped(mut body: Body, cap: usize) -> CappedBody {
    let declared = body.size_hint().lower();
    if declared > cap as u64 {
        return CappedBody::Refused;
    }
    let mut bytes = Vec::with_capacity(declared as usize);
    while let Some(frame) = next_frame(&mut body).await {
        let Ok(frame) = frame else {
            return CappedBody::Incomplete;
        };
        let Ok(data) = frame.into_data() else {
            continue;
        };
        if bytes.len() + data.len() > cap {
            return CappedBody::Refused;
        }
        bytes.extend_from_slice(&data);
    }
    CappedBody::Bytes(bytes)
}

async fn next_frame(body: &mut Body) -> Option<Result<Frame<Bytes>, axum::Error>> {
    std::future::poll_fn(|cx| Pin::new(&mut *body).poll_frame(cx)).await
}

// Closing on unread bytes resets the connection before the client reads the answer.
pub(super) struct DiscardOnDrop(Option<Body>);

impl DiscardOnDrop {
    pub(super) fn wrap(body: Body) -> Body {
        Body::new(DiscardOnDrop(Some(body)))
    }
}

impl HttpBody for DiscardOnDrop {
    type Data = Bytes;
    type Error = axum::Error;

    fn poll_frame(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
    ) -> Poll<Option<Result<Frame<Bytes>, axum::Error>>> {
        match self.get_mut().0.as_mut() {
            Some(body) => Pin::new(body).poll_frame(cx),
            None => Poll::Ready(None),
        }
    }

    fn is_end_stream(&self) -> bool {
        self.0.as_ref().is_none_or(Body::is_end_stream)
    }

    fn size_hint(&self) -> SizeHint {
        self.0
            .as_ref()
            .map_or_else(|| SizeHint::with_exact(0), Body::size_hint)
    }
}

impl Drop for DiscardOnDrop {
    fn drop(&mut self) {
        let Some(body) = self.0.take() else {
            return;
        };
        if body.is_end_stream() {
            return;
        }
        if let Ok(runtime) = tokio::runtime::Handle::try_current() {
            runtime.spawn(discard(body, DISCARD_BYTES, DISCARD_TIME));
        }
    }
}

pub(super) async fn discard(mut body: Body, max_bytes: u64, max_time: Duration) -> u64 {
    let mut discarded = 0;
    let _ = tokio::time::timeout(max_time, async {
        while discarded < max_bytes {
            match next_frame(&mut body).await {
                Some(Ok(frame)) => {
                    discarded += frame.data_ref().map_or(0, |data| data.len() as u64);
                }
                Some(Err(_)) | None => break,
            }
        }
    })
    .await;
    discarded
}

const PULL_CHUNK: u64 = 64 * 1024;

type ChunkRead = JoinHandle<std::io::Result<(File, Vec<u8>)>>;

pub(super) struct PullArchiveBody {
    file: Option<File>,
    reading: Option<ChunkRead>,
    remaining: u64,
    _lease: tempfile::TempDir,
}

impl PullArchiveBody {
    pub(super) fn new(file: File, length: u64, lease: tempfile::TempDir) -> Self {
        PullArchiveBody {
            file: Some(file),
            reading: None,
            remaining: length,
            _lease: lease,
        }
    }
}

impl HttpBody for PullArchiveBody {
    type Data = Bytes;
    type Error = std::io::Error;

    fn poll_frame(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
    ) -> Poll<Option<Result<Frame<Bytes>, std::io::Error>>> {
        let this = self.get_mut();
        if this.remaining == 0 {
            return Poll::Ready(None);
        }
        let reading = match this.reading.as_mut() {
            Some(reading) => reading,
            None => {
                let Some(mut file) = this.file.take() else {
                    return Poll::Ready(Some(Err(std::io::Error::other(
                        "the pull archive is no longer readable",
                    ))));
                };
                let wanted = this.remaining.min(PULL_CHUNK) as usize;
                this.reading.insert(tokio::task::spawn_blocking(move || {
                    let mut chunk = vec![0; wanted];
                    file.read_exact(&mut chunk)?;
                    Ok((file, chunk))
                }))
            }
        };
        let joined = match Pin::new(reading).poll(cx) {
            Poll::Pending => return Poll::Pending,
            Poll::Ready(joined) => joined,
        };
        this.reading = None;
        match joined {
            Ok(Ok((file, chunk))) => {
                this.file = Some(file);
                this.remaining -= chunk.len() as u64;
                Poll::Ready(Some(Ok(Frame::data(Bytes::from(chunk)))))
            }
            Ok(Err(error)) => Poll::Ready(Some(Err(error))),
            Err(error) => Poll::Ready(Some(Err(std::io::Error::other(error)))),
        }
    }

    fn is_end_stream(&self) -> bool {
        self.remaining == 0
    }

    fn size_hint(&self) -> SizeHint {
        SizeHint::with_exact(self.remaining)
    }
}
