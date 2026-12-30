//! The asynchronous OPFS calls of the store: the root and its folders,
//! a file's handles, and moving, removing and listing files.

use std::io;
use std::time::Duration;

use wasm_bindgen::{JsCast, JsValue};
use wasm_bindgen_futures::JsFuture;
use web_sys::{
    DomException, FileSystemDirectoryHandle, FileSystemFileHandle, FileSystemGetDirectoryOptions,
    FileSystemGetFileOptions, FileSystemReadWriteOptions, FileSystemSyncAccessHandle,
};

/// How often a handle another worker holds is asked for again, and the
/// first pause; each pause doubles, up to about two seconds in all.
const RETRIES: u32 = 8;
const FIRST_PAUSE: Duration = Duration::from_millis(10);

/// The error a JavaScript call threw, as an I/O error of its kind: a full
/// quota as `QuotaExceeded`, a file another worker holds as `WouldBlock`.
pub(super) fn js_error(value: JsValue) -> io::Error {
    let name = value
        .dyn_ref::<DomException>()
        .map(DomException::name)
        .unwrap_or_default();
    let kind = match name.as_str() {
        "QuotaExceededError" => io::ErrorKind::QuotaExceeded,
        "NotFoundError" => io::ErrorKind::NotFound,
        "NoModificationAllowedError" | "InvalidStateError" => io::ErrorKind::WouldBlock,
        _ => io::ErrorKind::Other,
    };
    io::Error::new(kind, crate::texts::error::opfs_failed(name))
}

pub(super) async fn awaited(promise: js_sys::Promise) -> io::Result<JsValue> {
    JsFuture::from(promise).await.map_err(js_error)
}

/// The origin's OPFS root, from the worker's navigator.
pub(super) async fn root() -> io::Result<FileSystemDirectoryHandle> {
    let scope: web_sys::WorkerGlobalScope = js_sys::global().unchecked_into();
    let root = awaited(scope.navigator().storage().get_directory()).await?;
    Ok(root.unchecked_into())
}

/// The folder `name` in `parent`, created when `create`; `None` when it is
/// not there.
pub(super) async fn directory(
    parent: &FileSystemDirectoryHandle,
    name: &str,
    create: bool,
) -> io::Result<Option<FileSystemDirectoryHandle>> {
    let options = FileSystemGetDirectoryOptions::new();
    options.set_create(create);
    match awaited(parent.get_directory_handle_with_options(name, &options)).await {
        Ok(folder) => Ok(Some(folder.unchecked_into())),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error),
    }
}

/// The folder of `name`'s space and its file name.
pub(super) fn split(name: &str) -> io::Result<(&str, &str)> {
    name.split_once('/').ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            crate::texts::error::opfs_name_without_space(name),
        )
    })
}

/// Opens `name` with a sync access handle, asking again while another
/// worker holds it and the store is not `given_up`; `None` when the folder
/// does not hold it.
pub(super) async fn open_file(
    folder: &FileSystemDirectoryHandle,
    name: &str,
    given_up: &dyn Fn() -> bool,
) -> io::Result<Option<(FileSystemFileHandle, FileSystemSyncAccessHandle)>> {
    let (space, file) = split(name)?;
    let Some(space) = directory(folder, space, false).await? else {
        return Ok(None);
    };
    let file = match awaited(space.get_file_handle(file)).await {
        Ok(file) => file.unchecked_into::<FileSystemFileHandle>(),
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error),
    };
    let handle = access(&file, given_up).await?;
    Ok(Some((file, handle)))
}

/// A sync access handle on `file`, asked for again on a short backoff
/// while another worker still holds one.
pub(super) async fn access(
    file: &FileSystemFileHandle,
    given_up: &dyn Fn() -> bool,
) -> io::Result<FileSystemSyncAccessHandle> {
    let mut pause = FIRST_PAUSE;
    let mut tries = 0;
    loop {
        match opened(file).await {
            // A handle that comes after the store was given up is the next
            // owner's: it is let go before anything writes through it.
            Ok(handle) if given_up() => {
                handle.close();
                return Err(given_up_error());
            }
            Ok(handle) => return Ok(handle),
            // A store given up asks no longer: its tab handed the database
            // on, and the handle is the next owner's to take.
            Err(error) if error.kind() == io::ErrorKind::WouldBlock && given_up() => {
                return Err(given_up_error());
            }
            Err(error) if error.kind() == io::ErrorKind::WouldBlock && tries < RETRIES => {
                tries += 1;
                crate::sync::time::sleep(pause).await;
                pause *= 2;
                if given_up() {
                    return Err(given_up_error());
                }
            }
            Err(error) if error.kind() == io::ErrorKind::WouldBlock => {
                return Err(io::Error::other(crate::texts::error::OPFS_HELD_ELSEWHERE));
            }
            Err(error) => return Err(error),
        }
    }
}

/// A sync access handle on `file`, opened by a task of its own: the open
/// goes on when the call that asked is dropped, and the task closes the
/// handle that no one takes, so that it does not keep the file locked.
async fn opened(file: &FileSystemFileHandle) -> io::Result<FileSystemSyncAccessHandle> {
    let (sender, receiver) = tokio::sync::oneshot::channel();
    let opening = file.create_sync_access_handle();
    wasm_bindgen_futures::spawn_local(async move {
        let handle = awaited(opening)
            .await
            .map(|handle| Unclaimed(Some(handle.unchecked_into())));
        // Dropped unsent, or unread in the channel, it closes the handle.
        let _ = sender.send(handle);
    });
    match receiver.await {
        Ok(handle) => handle.map(Unclaimed::take),
        Err(_) => Err(io::Error::from(io::ErrorKind::Interrupted)),
    }
}

/// A handle on its way to the call that asked for it, closed when it is
/// dropped before that call takes it.
struct Unclaimed(Option<FileSystemSyncAccessHandle>);

impl Unclaimed {
    fn take(mut self) -> FileSystemSyncAccessHandle {
        self.0.take().expect("a handle is taken once")
    }
}

impl Drop for Unclaimed {
    fn drop(&mut self) {
        if let Some(handle) = self.0.take() {
            handle.close();
        }
    }
}

/// Creates `name` with `bytes`, flushed, and opens it.
pub(super) async fn create_file(
    folder: &FileSystemDirectoryHandle,
    name: &str,
    bytes: &[u8],
    given_up: &dyn Fn() -> bool,
) -> io::Result<(FileSystemFileHandle, FileSystemSyncAccessHandle)> {
    let (space, file) = split(name)?;
    let space = directory(folder, space, true)
        .await?
        .ok_or_else(|| io::Error::from(io::ErrorKind::NotFound))?;
    let options = FileSystemGetFileOptions::new();
    options.set_create(true);
    let file: FileSystemFileHandle = awaited(space.get_file_handle_with_options(file, &options))
        .await?
        .unchecked_into();
    let handle = access(&file, given_up).await?;
    let written = handle
        .write_with_u8_array_and_options(bytes, &FileSystemReadWriteOptions::new())
        .map_err(js_error);
    let flushed = written.and_then(|written| match written as usize == bytes.len() {
        true => handle.flush().map_err(js_error),
        false => Err(io::Error::from(io::ErrorKind::QuotaExceeded)),
    });
    if let Err(error) = flushed {
        handle.close();
        let _ = awaited(space.remove_entry(name_of(name))).await;
        return Err(error);
    }
    Ok((file, handle))
}

pub(super) fn name_of(name: &str) -> &str {
    name.rsplit_once('/').map_or(name, |(_, file)| file)
}

/// Moves the closed `file` to `to`, always naming the folder: WebKit
/// knows `move` only with it.
pub(super) async fn move_file(
    folder: &FileSystemDirectoryHandle,
    file: &FileSystemFileHandle,
    to: &str,
) -> io::Result<()> {
    let (space, name) = split(to)?;
    let space = directory(folder, space, true)
        .await?
        .ok_or_else(|| io::Error::from(io::ErrorKind::NotFound))?;
    let moving = js_sys::Reflect::get(file, &"move".into()).map_err(js_error)?;
    let moving: js_sys::Function = moving.dyn_into().map_err(|_| {
        io::Error::new(
            io::ErrorKind::Unsupported,
            crate::texts::error::OPFS_NO_MOVE,
        )
    })?;
    let promise = moving
        .call2(file, &space, &name.into())
        .map_err(js_error)?
        .unchecked_into::<js_sys::Promise>();
    awaited(promise).await.map(|_| ())
}

pub(super) async fn remove(folder: &FileSystemDirectoryHandle, name: &str) -> io::Result<()> {
    let (space, file) = split(name)?;
    let Some(space) = directory(folder, space, false).await? else {
        return Ok(());
    };
    match awaited(space.remove_entry(file)).await {
        Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
        _ => Ok(()),
    }
}

/// The names and kinds of what `folder` holds.
pub(super) async fn entries(
    folder: &FileSystemDirectoryHandle,
) -> io::Result<Vec<(String, String)>> {
    let iterator = folder.entries();
    let mut out = Vec::new();
    loop {
        let next = js_sys::Reflect::get(&iterator, &"next".into()).map_err(js_error)?;
        let next: js_sys::Function = next.unchecked_into();
        let step = awaited(next.call0(&iterator).map_err(js_error)?.unchecked_into()).await?;
        if js_sys::Reflect::get(&step, &"done".into())
            .map_err(js_error)?
            .is_truthy()
        {
            return Ok(out);
        }
        let pair: js_sys::Array = js_sys::Reflect::get(&step, &"value".into())
            .map_err(js_error)?
            .unchecked_into();
        let name = pair.get(0).as_string().unwrap_or_default();
        let kind = js_sys::Reflect::get(&pair.get(1), &"kind".into())
            .map_err(js_error)?
            .as_string()
            .unwrap_or_default();
        out.push((name, kind));
    }
}

/// The error of a call on a store given up.
pub(super) fn given_up_error() -> io::Error {
    io::Error::new(
        io::ErrorKind::NotConnected,
        crate::texts::error::OPFS_GIVEN_UP,
    )
}
