//! Keep the beta schema in a separate directory so switching image tags is reversible.

use anyhow::{Context, Result, ensure};
use sqlx::{Connection, SqliteConnection, sqlite::SqliteConnectOptions};
use std::{
    fs::{self, File, OpenOptions},
    io,
    os::unix::fs::{MetadataExt, OpenOptionsExt, PermissionsExt},
    path::{Path, PathBuf},
};

const DIRECTORY: &str = ".beta";

pub(crate) async fn directory(stable: &Path, initialize: bool) -> Result<PathBuf> {
    let beta = stable.join(DIRECTORY);
    match beta.symlink_metadata() {
        Ok(meta) => {
            ensure!(meta.is_dir(), "Beta data must be a real directory");
            return Ok(beta);
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(error) => return Err(error.into()),
    }
    ensure!(
        initialize,
        "Start the beta container to initialize its data first"
    );

    fs::create_dir_all(stable).context("Cannot prepare the beta data mount")?;
    let staging = tempfile::Builder::new()
        .prefix(".beta-init-")
        .tempdir_in(stable)?;
    let source = stable.join("keyhunter.db");
    if open_stable(&source)?.is_some() {
        let copy = staging.path().join("keyhunter.db");
        let mut original = SqliteConnection::connect_with(
            &SqliteConnectOptions::new().filename(source).read_only(true),
        )
        .await
        .context("Cannot open stable database for the beta snapshot")?;
        sqlx::query("VACUUM INTO ?")
            .bind(copy.to_str().context("Beta data path is not valid UTF-8")?)
            .execute(&mut original)
            .await
            .context("Cannot snapshot the stable database for beta")?;
        original.close().await?;
        fs::set_permissions(&copy, fs::Permissions::from_mode(0o600))?;

        let mut snapshot =
            SqliteConnection::connect_with(&SqliteConnectOptions::new().filename(&copy)).await?;
        let has_channels: bool = sqlx::query_scalar(
            "SELECT EXISTS(SELECT 1 FROM sqlite_schema WHERE name='notification_channel')",
        )
        .fetch_one(&mut snapshot)
        .await?;
        if has_channels {
            sqlx::query("UPDATE notification_channel SET enabled=0")
                .execute(&mut snapshot)
                .await?;
        }
        let has_outbox: bool = sqlx::query_scalar(
            "SELECT EXISTS(SELECT 1 FROM sqlite_schema WHERE name='alert_outbox')",
        )
        .fetch_one(&mut snapshot)
        .await?;
        if has_outbox {
            sqlx::query("UPDATE alert_outbox SET state='cancelled' WHERE state='pending'")
                .execute(&mut snapshot)
                .await?;
        }
        snapshot.close().await?;
    }
    for name in ["igdb-credentials.json", "bootstrap-token"] {
        if let Some(mut input) = open_stable(&stable.join(name))? {
            let mut output = OpenOptions::new()
                .write(true)
                .create_new(true)
                .mode(0o600)
                .open(staging.path().join(name))?;
            io::copy(&mut input, &mut output)?;
            output.sync_all()?;
        }
    }
    // Publish only a complete snapshot. A competing start can already have published its own.
    if let Err(error) = fs::rename(staging.path(), &beta)
        && !beta.symlink_metadata().is_ok_and(|meta| meta.is_dir())
    {
        return Err(error).context("Cannot publish beta data");
    }
    Ok(beta)
}

fn open_stable(path: &Path) -> Result<Option<File>> {
    match File::options()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(path)
    {
        Ok(file) => {
            let meta = file.metadata()?;
            ensure!(
                meta.is_file() && meta.nlink() == 1,
                "Stable data must be a regular, singly linked file"
            );
            Ok(Some(file))
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error).context("Cannot open stable data for beta"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn beta_uses_a_snapshot_and_keeps_stable_data_unchanged() {
        let temp = tempfile::tempdir().unwrap();
        let db_path = temp.path().join("keyhunter.db");
        let mut stable = SqliteConnection::connect_with(
            &SqliteConnectOptions::new()
                .filename(&db_path)
                .create_if_missing(true),
        )
        .await
        .unwrap();
        let migrator = sqlx::migrate!("./migrations");
        migrator.run_to(31, &mut stable).await.unwrap();
        sqlx::raw_sql(
            "CREATE TABLE wish (title TEXT);
             INSERT INTO wish VALUES('stable wish');
             UPDATE notification_channel SET enabled=1 WHERE kind='ntfy';",
        )
        .execute(&mut stable)
        .await
        .unwrap();
        stable.close().await.unwrap();

        let beta = directory(temp.path(), true).await.unwrap();
        let mut snapshot = SqliteConnection::connect_with(
            &SqliteConnectOptions::new().filename(beta.join("keyhunter.db")),
        )
        .await
        .unwrap();
        migrator.run(&mut snapshot).await.unwrap();
        assert_eq!(
            version(&mut snapshot).await,
            migrator.iter().map(|m| m.version).max().unwrap()
        );
        let title: String = sqlx::query_scalar("SELECT title FROM wish")
            .fetch_one(&mut snapshot)
            .await
            .unwrap();
        assert_eq!(title, "stable wish");
        let enabled: bool =
            sqlx::query_scalar("SELECT enabled FROM notification_channel WHERE kind='ntfy'")
                .fetch_one(&mut snapshot)
                .await
                .unwrap();
        assert!(!enabled);
        sqlx::query("UPDATE wish SET title='beta wish'")
            .execute(&mut snapshot)
            .await
            .unwrap();
        assert_eq!(directory(temp.path(), true).await.unwrap(), beta);

        let mut stable =
            SqliteConnection::connect_with(&SqliteConnectOptions::new().filename(db_path))
                .await
                .unwrap();
        let title: String = sqlx::query_scalar("SELECT title FROM wish")
            .fetch_one(&mut stable)
            .await
            .unwrap();
        assert_eq!(title, "stable wish");
        let enabled: bool =
            sqlx::query_scalar("SELECT enabled FROM notification_channel WHERE kind='ntfy'")
                .fetch_one(&mut stable)
                .await
                .unwrap();
        assert!(enabled);
        assert_eq!(version(&mut stable).await, 31);
    }

    async fn version(db: &mut SqliteConnection) -> i64 {
        sqlx::query_scalar("SELECT MAX(version) FROM _sqlx_migrations")
            .fetch_one(db)
            .await
            .unwrap()
    }
}
