# `@salivo/sqlite`

Embedded async SQLite database driver and query builder for **Salivo**.

```salivo
module main;

><salivo_sqlite::{open_in_memory, execute};

func main() -> int {
    let conn_res = open_in_memory();
    match conn_res {
        Result.Ok(conn) => {
            let res = execute(conn, "CREATE TABLE users (id INT, name TEXT);");
            outln("SQLite Success!");
        },
        Result.Err(e) => {
            outln("SQLite Error");
        }
    }
    return 0;
}
```
