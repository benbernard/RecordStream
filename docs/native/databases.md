# Database commands

## Save JSON lines in a new SQLite file

```sh
printf '%s\n' '{"id":7,"price":2.50,"tags":["red","blue"]}' | recs todb sales.db
recs fromdb sales.db
# {"id":7,"price":2.5,"tags":["red","blue"]}
```

A path ending in `.db`, `.sqlite` or `.sqlite3` selects this shorthand.
For other filenames use `--sqlite FILE`. Give the table as the next argument
or with `--table NAME`. It defaults to `recs`. Both commands accept
`--help-sqlite`. The full native topic is also under `recs help --sqlite`.

```sh
recs todb --sqlite archive orders < orders.jsonl
recs fromdb --sqlite archive --sql 'SELECT * FROM orders LIMIT 5'
```

The shorthand keeps the input's id field, adds columns as new keys arrive
and writes absent values as SQL NULL. It uses one transaction. A failed
insert rolls back schema changes and previous rows from the same invocation.
Existing tables keep their constraints. `--drop` explicitly replaces a table.
Use `-k` to select fields or declare SQL types. Empty input can create an
empty file. A first empty object cannot supply a schema for a new table.

Ordinary inferred columns use SQLite's dynamic typing. A first value that
is an array, object or boolean selects a `RECS_JSON TEXT` column. The reader
decodes those values. A later object in an ordinary scalar column stays
JSON text. A large integer outside SQLite's signed range becomes text.
Opening for reading with the shorthand never creates a missing file.

## Existing syntax

```sh
recs todb --table events -k 'name=TEXT,amount=REAL' --dbfile events.sqlite
recs fromdb --table events --dbfile events.sqlite
recs fromdb --table orders --type pg --user analyst --db warehouse --host localhost --port 5432
recs fromdb --sql 'SELECT * FROM orders' --type mysql --user analyst --dbname warehouse --host localhost
```

Place operation options before the connection options. Perl treats arguments
following `todb --dbfile FILE` as input filenames. Put `fromdb --sql` or
`--table` before `--type` and `--dbfile` too. The default CLI rejects a
query supplied only after those connection options, before opening a
database. A late `--table` or
`--drop` therefore produces a file warning and leaves the table alone when
there are no readable input files. The `--ts` dialect and the SQLite
shorthand accept the table option after the database path.

With the Perl syntax the default SQLite file is `testDb`. Insertions infer
the first record's keys, create an auto-increment id and default untyped
fields to VARCHAR(255). Undefined input becomes an empty string. Untyped
values are truncated at 255 characters. A supplied id can therefore collide
with the generated column. The easy syntax above avoids this collision.
PostgreSQL uses a generated identity column. Perl's generic
`AUTO_INCREMENT` fails on PostgreSQL for fresh tables.

The Rust build includes PostgreSQL, MySQL and Oracle drivers by default.
Oracle uses `--type oracle --db SERVICE` with the DBHandle username and
credential options. It loads the external Oracle Client library on demand.
The Rust unit test `oracle_plan` checks parsing, generated identity columns
and positional binds. No live Oracle instance was used. Server login, client
discovery, schema creation and value conversion on Oracle remain unverified.

The fatpacked Perl CLI lacks the separate `--port` option present in the
PostgreSQL source. The differential runner puts the loopback port into
the DBI host option. Native accepts either form. Database values are bound
parameters. The debug trace masks credential fields. Neither query errors
nor connection errors print the driver-provided text.

For PostgreSQL the native driver recognizes PGHOST, PGPORT, PGUSER,
PGPASSWORD, PGPASSFILE and the standard per-user password file. On Unix
the password file must deny all group and other access. PGSSLMODE defaults
to prefer. The require and verify modes use certificate verification.
For MySQL the native driver recognizes MYSQL_TCP_PORT, MYSQL_PWD and the
REQUIRED or VERIFY variants of MYSQL_SSL_MODE. Use a secure connection for
remote data. The DBI command-line credential option remains available.
Avoid placing secrets in a shell command, which can expose them in process
listings or history.

## Reproduce the checks

```sh
python3 native/tests/sqlite.py
python3 native/tests/servers.py --report servers.json
```

The second check needs Docker and the reference drivers in the workflow.
It creates disposable PostgreSQL 16 and MariaDB 11.4 containers with
loopback-only ports, fresh credentials and temporary storage. It compares
reads and writes through all three CLIs, including numeric types, NULL,
booleans, Unicode and binary payloads. It checks bad credentials and quoted
identifiers separately. MariaDB exercises the MySQL protocol. Oracle is
outside these checks. In particular, this does not verify remote TLS,
client certificate authentication or server-specific extensions.

In [51 paired trials](results/database.csv) the server-enabled release
grew from 28,274,008 to 31,079,016 bytes. Median empty-input startup
was 1.59 ms without and 1.64 ms with the drivers. With one input record
the medians were 1.611 and 1.683 ms. Both builds included SQLite and MongoDB.

To measure what linking the server clients costs on the same source tree,
run the following from a clean checkout.

```sh
cargo build --locked --release --manifest-path native/Cargo.toml --no-default-features
cp native/target/release/recs native/target/without-servers
cargo build --locked --release --manifest-path native/Cargo.toml
python3 native/bench/database.py native/target/without-servers native/target/release/recs
```

[The server result ledger](results/servers.json) records 11 PostgreSQL and
10 MariaDB comparisons. The native binary encoded invalid high bytes as Unicode code
points. Both DBI writes double-encoded the non-ASCII sample when fed raw
UTF-8. The PostgreSQL reader also printed a wide-character warning.
The native writes retained the original characters. The TS MySQL writer
failed on its SQL identifier quoting in the tested MariaDB configuration.
