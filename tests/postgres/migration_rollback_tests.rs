//! Check migration coverage and reversible schema changes on an empty database.

use super::helpers::{BoxError, PostgresCluster, postgres_cluster};
use super::migrations::MIGRATIONS;
use cap_std::fs_utf8::Dir;
use diesel::{
    Connection, PgConnection, RunQueryDsl, connection::SimpleConnection, dsl::sql, sql_types::Text,
};
use rstest::rstest;
use std::collections::BTreeSet;
use uuid::Uuid;

#[test]
fn registry_covers_each_migration_directory_once() -> Result<(), BoxError> {
    let root = Dir::open_ambient_dir("migrations", cap_std::ambient_authority())?;
    let mut directories = BTreeSet::new();
    for entry in root.entries()? {
        let entry = entry?;
        if entry.file_type()?.is_dir() {
            directories.insert(entry.file_name()?);
        }
    }
    for &(name, up, down) in MIGRATIONS {
        assert!(
            directories.remove(name),
            "missing or repeated migration {name}"
        );
        let directory = root.open_dir(name)?;
        for (file, registered) in [("up.sql", up), ("down.sql", down)] {
            assert_eq!(
                directory.read_to_string(file)?,
                registered,
                "incorrect SQL registered for {name}/{file}"
            );
        }
    }
    assert!(
        directories.is_empty(),
        "unregistered migrations {directories:?}"
    );
    Ok(())
}

#[rstest]
fn migrations_restore_each_predecessor(
    postgres_cluster: Result<PostgresCluster, BoxError>,
) -> Result<(), BoxError> {
    // Stay synchronous so the pgtestkit guard can clean up on this thread.
    let database =
        postgres_cluster?.temporary_database(format!("rollback_{}", Uuid::new_v4().simple()))?;
    let mut conn = PgConnection::establish(database.url())?;
    // The base migration leaves shared extensions installed on rollback.
    conn.batch_execute("CREATE EXTENSION IF NOT EXISTS pgcrypto")?;
    let catalogue = |connection: &mut PgConnection| {
        sql::<Text>(include_str!("migration_catalogue.sql")).load::<String>(connection)
    };
    let mut history = vec![catalogue(&mut conn)?];
    for &(_, up, _) in MIGRATIONS {
        conn.batch_execute(up)?;
        history.push(catalogue(&mut conn)?);
    }
    for (&(name, _, down), before) in MIGRATIONS.iter().zip(&history).rev() {
        conn.batch_execute(down)?;
        assert_eq!(
            &catalogue(&mut conn)?,
            before,
            "rollback of {name} must restore its predecessor"
        );
    }
    for (&(name, up, _), after) in MIGRATIONS.iter().zip(history.iter().skip(1)) {
        conn.batch_execute(up)?;
        assert_eq!(
            &catalogue(&mut conn)?,
            after,
            "reapplying {name} must restore its schema"
        );
    }
    Ok(())
}
