//! NOC-652 spike: times the same SQLite work on three VFSes in a dedicated
//! worker: `memory`, `relaxed-idb` (IndexedDB) and `opfs-sahpool` (OPFS).
use js_sys::{Function, Reflect};
use sqlite_wasm_rs as ffi;
#[cfg(feature = "idb")]
use sqlite_wasm_vfs::relaxed_idb;
#[cfg(feature = "sah")]
use sqlite_wasm_vfs::sahpool;
use std::ffi::{CStr, CString};
use wasm_bindgen::prelude::*;

fn now() -> f64 {
    let perf = Reflect::get(&js_sys::global(), &"performance".into()).unwrap();
    let f: Function = Reflect::get(&perf, &"now".into()).unwrap().into();
    f.call0(&perf).unwrap().as_f64().unwrap()
}

struct Db(*mut ffi::sqlite3);
impl Db {
    fn open(name: &str, vfs: &str) -> Result<Db, String> {
        let mut db = std::ptr::null_mut();
        let n = CString::new(name).unwrap();
        let v = CString::new(vfs).unwrap();
        let rc = unsafe {
            ffi::sqlite3_open_v2(
                n.as_ptr(),
                &mut db,
                ffi::SQLITE_OPEN_READWRITE | ffi::SQLITE_OPEN_CREATE,
                v.as_ptr(),
            )
        };
        if rc != ffi::SQLITE_OK {
            return Err(format!("open rc={rc}"));
        }
        Ok(Db(db))
    }
    fn exec(&self, sql: &str) -> Result<(), String> {
        let s = CString::new(sql).unwrap();
        let mut err = std::ptr::null_mut();
        let rc =
            unsafe { ffi::sqlite3_exec(self.0, s.as_ptr(), None, std::ptr::null_mut(), &mut err) };
        if rc != ffi::SQLITE_OK {
            let msg = if err.is_null() {
                String::new()
            } else {
                unsafe { CStr::from_ptr(err) }
                    .to_string_lossy()
                    .into_owned()
            };
            return Err(format!("{sql}: rc={rc} {msg}"));
        }
        Ok(())
    }
    fn scalar(&self, sql: &str) -> Result<i64, String> {
        let s = CString::new(sql).unwrap();
        let mut st = std::ptr::null_mut();
        unsafe {
            if ffi::sqlite3_prepare_v2(self.0, s.as_ptr(), -1, &mut st, std::ptr::null_mut())
                != ffi::SQLITE_OK
            {
                return Err(format!("prepare {sql}"));
            }
            let v = if ffi::sqlite3_step(st) == ffi::SQLITE_ROW {
                ffi::sqlite3_column_int64(st, 0)
            } else {
                -1
            };
            ffi::sqlite3_finalize(st);
            Ok(v)
        }
    }
}
impl Drop for Db {
    fn drop(&mut self) {
        unsafe {
            ffi::sqlite3_close(self.0);
        }
    }
}

const ROW: &str = "'xxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxx'";

/// phase "write": fresh database, writes, reads; phase "reopen": opens the
/// database a previous worker wrote (for relaxed-idb this times the preload).
#[wasm_bindgen]
pub async fn run(vfs: String, phase: String, single: u32, batch: u32, blob_mb: u32) -> String {
    match run_inner(&vfs, &phase, single, batch, blob_mb).await {
        Ok(s) => s,
        Err(e) => format!(
            "{{\"vfs\":\"{vfs}\",\"phase\":\"{phase}\",\"error\":{:?}}}",
            e
        ),
    }
}

async fn run_inner(
    vfs: &str,
    phase: &str,
    single: u32,
    batch: u32,
    blob_mb: u32,
) -> Result<String, String> {
    let t0 = now();
    let (vfs_name, sync) = match vfs {
        "memory" => ("memvfs", "OFF"),
        #[cfg(feature = "idb")]
        "relaxed-idb" => {
            relaxed_idb::install::<ffi::WasmOsCallback>(
                &relaxed_idb::RelaxedIdbCfg::default(),
                false,
            )
            .await
            .map_err(|e| format!("install relaxed-idb: {e:?}"))?;
            ("relaxed-idb", "OFF")
        }
        #[cfg(feature = "sah")]
        "opfs-sahpool" => {
            sahpool::install::<ffi::WasmOsCallback>(&sahpool::OpfsSAHPoolCfg::default(), false)
                .await
                .map_err(|e| format!("install opfs-sahpool: {e:?}"))?;
            ("opfs-sahpool", "FULL")
        }
        other => return Err(format!("unknown vfs {other}")),
    };
    let install_ms = now() - t0;
    let name = "/bench.db";
    let t1 = now();
    let db = Db::open(name, vfs_name)?;
    db.exec(&format!("PRAGMA synchronous={sync}"))?;
    let open_ms = now() - t1;
    if phase == "reopen" {
        let t = now();
        let rows = db.scalar("SELECT count(*) FROM t")?;
        let bytes =
            db.scalar("SELECT page_count*page_size FROM pragma_page_count, pragma_page_size")?;
        let read_ms = now() - t;
        return Ok(format!(
            "{{\"vfs\":\"{vfs}\",\"phase\":\"reopen\",\"installMs\":{install_ms:.1},\"openMs\":{open_ms:.1},\"rows\":{rows},\"bytes\":{bytes},\"countMs\":{read_ms:.1}}}"
        ));
    }
    db.exec("DROP TABLE IF EXISTS t; DROP TABLE IF EXISTS b; CREATE TABLE t(id INTEGER PRIMARY KEY, v TEXT); CREATE TABLE b(id INTEGER PRIMARY KEY, v BLOB)")?;
    let t2 = now();
    for i in 0..single {
        db.exec(&format!(
            "BEGIN; INSERT INTO t(v) VALUES ({ROW}||{i}); COMMIT"
        ))?;
    }
    let single_ms = now() - t2;
    let t3 = now();
    db.exec("BEGIN")?;
    for i in 0..batch {
        db.exec(&format!("INSERT INTO t(v) VALUES ({ROW}||{i})"))?;
    }
    db.exec("COMMIT")?;
    let batch_ms = now() - t3;
    let t4 = now();
    db.exec("BEGIN")?;
    for _ in 0..blob_mb {
        db.exec("INSERT INTO b(v) VALUES (randomblob(1048576))")?;
    }
    db.exec("COMMIT")?;
    let blob_ms = now() - t4;
    let t5 = now();
    let rows = db.scalar("SELECT count(*) FROM t WHERE v LIKE '%9'")?;
    let scan_ms = now() - t5;
    let bytes =
        db.scalar("SELECT page_count*page_size FROM pragma_page_count, pragma_page_size")?;
    Ok(format!(
        "{{\"vfs\":\"{vfs}\",\"phase\":\"write\",\"installMs\":{install_ms:.1},\"openMs\":{open_ms:.1},\"singleTx\":{single},\"singleTxMs\":{single_ms:.1},\"perWriteMs\":{:.3},\"batchRows\":{batch},\"batchMs\":{batch_ms:.1},\"blobMb\":{blob_mb},\"blobMs\":{blob_ms:.1},\"scanMs\":{scan_ms:.1},\"scanHits\":{rows},\"bytes\":{bytes}}}",
        single_ms / single.max(1) as f64
    ))
}
