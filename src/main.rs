mod cli;
mod import;
mod mcp;
mod query;
mod search;

use std::io::Write;

use anyhow::{Context, Result};
use clap::Parser;

use crate::cli::{Cli, Command};

fn main() {
    let cli = Cli::parse();
    // Not locked: the mcp command writes to stdout from tokio's blocking
    // threads, which would deadlock against a lock held here.
    if let Err(e) = run(cli, &mut std::io::stdout()) {
        eprintln!("Error: {e:#}");
        std::process::exit(1);
    }
}

fn run(cli: Cli, out: &mut impl Write) -> Result<()> {
    match cli.command {
        Command::Import { archives, verbose } => {
            let conn = rusqlite::Connection::open(&cli.db)
                .with_context(|| format!("failed to open {}", cli.db.display()))?;
            import::import_archives(&conn, &archives, verbose)
        }
        Command::Search(args) => {
            let conn = query::open_read_only(&cli.db)?;
            search::run(&conn, out, &args)
        }
        Command::Query { sql, limit, format } => {
            let conn = query::open_read_only(&cli.db)?;
            query::run_query(&conn, out, format, &sql, &[], (limit > 0).then_some(limit))
        }
        Command::Mcp { http } => match http {
            Some(addr) => mcp::run_http(&cli.db, addr),
            None => mcp::run_stdio(&cli.db),
        },
        Command::Schema { format } => {
            let conn = query::open_read_only(&cli.db)?;
            query::print_schema(&conn, out, format)
        }
    }
}

#[cfg(test)]
#[allow(
    clippy::unwrap_used,
    reason = "Test setup and assertions should fail immediately on errors."
)]
mod tests {
    use std::fs::File;
    use std::io::Write;
    use std::path::{Path, PathBuf};

    use clap::Parser;

    use super::*;

    fn make_archive(dir: &Path, name: &str, files: &[(&str, String)]) -> PathBuf {
        let path = dir.join(name);
        let mut zip = zip::ZipWriter::new(File::create(&path).unwrap());
        let options = zip::write::SimpleFileOptions::default();
        for (entry, content) in files {
            zip.start_file(*entry, options).unwrap();
            zip.write_all(content.as_bytes()).unwrap();
        }
        zip.finish().unwrap();
        path
    }

    fn account_js(account_id: &str, username: &str, display_name: &str) -> String {
        format!(
            r#"window.YTD.account.part0 = [ {{ "account": {{ "email": "x@example.com", "createdVia": "web", "username": "{username}", "accountId": "{account_id}", "createdAt": "2010-01-01T00:00:00.000Z", "accountDisplayName": "{display_name}" }} }} ]"#
        )
    }

    fn tweet_js(id: &str, text: &str, created_at: &str, extra: &str) -> String {
        format!(
            r#"{{ "tweet": {{ "id_str": "{id}", "full_text": "{text}", "created_at": "{created_at}", "retweet_count": "1", "favorite_count": "2", "source": "<a href=\"https://example.com\">app</a>", "lang": "ja"{extra} }} }}"#
        )
    }

    fn alice_archive(dir: &Path) -> PathBuf {
        let tweets = format!(
            "window.YTD.tweets.part0 = [ {}, {} ]",
            tweet_js(
                "1001",
                "旅行の写真 #travel",
                "Mon Sep 24 03:35:21 +0000 2018",
                r#", "entities": { "hashtags": [ { "text": "travel" } ], "user_mentions": [], "urls": [ { "expanded_url": "https://example.com/travel" } ] }, "extended_entities": { "media": [ { "media_url_https": "https://pbs.twimg.com/1.jpg", "type": "photo" } ] }"#
            ),
            tweet_js(
                "1002",
                "@carol それな",
                "Tue Sep 25 10:00:00 +0000 2018",
                r#", "in_reply_to_status_id_str": "999", "in_reply_to_user_id_str": "333", "in_reply_to_screen_name": "carol", "entities": { "user_mentions": [ { "screen_name": "carol" } ] }"#
            ),
        );
        let deleted = format!(
            "window.YTD.deleted_tweets.part0 = [ {} ]",
            tweet_js("1003", "消したい過去", "Wed Sep 26 00:00:00 +0000 2018", ""),
        );
        let likes = r#"window.YTD.like.part0 = [
            { "like": { "tweetId": "2001", "fullText": "いいねされた旅行の話", "expandedUrl": "https://x.com/i/web/status/2001" } },
            { "like": { "tweetId": "2002", "fullText": "another liked tweet" } }
        ]"#;
        let follower = r#"window.YTD.follower.part0 = [ { "follower": { "accountId": "501", "userLink": "https://twitter.com/intent/user?user_id=501" } } ]"#;
        let following = r#"window.YTD.following.part0 = [ { "following": { "accountId": "502", "userLink": "https://twitter.com/intent/user?user_id=502" } } ]"#;
        make_archive(
            dir,
            "alice.zip",
            &[
                ("data/account.js", account_js("111", "alice", "Alice")),
                ("data/tweets.js", tweets),
                ("data/deleted-tweets.js", deleted),
                ("data/like.js", likes.to_string()),
                ("data/follower.js", follower.to_string()),
                ("data/following.js", following.to_string()),
            ],
        )
    }

    fn bob_archive(dir: &Path) -> PathBuf {
        // tweets-part1.js exercises the split-file name matching.
        let tweets = format!(
            "window.YTD.tweets.part1 = [ {} ]",
            tweet_js(
                "1101",
                "旅行から帰ってきた",
                "Thu Jan 02 12:00:00 +0000 2020",
                ""
            ),
        );
        let likes = r#"window.YTD.like.part0 = [
            { "like": { "tweetId": "2001", "fullText": "いいねされた旅行の話", "expandedUrl": "https://x.com/i/web/status/2001" } }
        ]"#;
        make_archive(
            dir,
            "bob.zip",
            &[
                ("data/account.js", account_js("222", "bob", "Bob")),
                ("data/tweets-part1.js", tweets),
                ("data/like.js", likes.to_string()),
            ],
        )
    }

    fn run_cli(args: &[&str]) -> String {
        let cli = Cli::try_parse_from(args).unwrap();
        let mut out = Vec::new();
        run(cli, &mut out).unwrap();
        String::from_utf8(out).unwrap()
    }

    fn setup() -> (tempfile::TempDir, String) {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("test.db").to_str().unwrap().to_string();
        let alice = alice_archive(dir.path());
        let bob = bob_archive(dir.path());
        run_cli(&[
            "twarq",
            "import",
            "--db",
            &db,
            alice.to_str().unwrap(),
            bob.to_str().unwrap(),
        ]);
        (dir, db)
    }

    fn jsonl(output: &str) -> Vec<serde_json::Value> {
        output
            .lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect()
    }

    #[test]
    fn search_spans_accounts() {
        let (_dir, db) = setup();

        let rows = jsonl(&run_cli(&["twarq", "search", "--db", &db, "旅行"]));
        assert_eq!(rows.len(), 2);
        let usernames: Vec<&str> = rows
            .iter()
            .map(|r| r["username"].as_str().unwrap())
            .collect();
        assert_eq!(usernames, ["bob", "alice"]); // newest first

        let rows = jsonl(&run_cli(&[
            "twarq",
            "search",
            "--db",
            &db,
            "旅行",
            "--account",
            "Alice",
        ]));
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0]["id"], "1001");
        assert_eq!(rows[0]["created_at"], "2018-09-24 03:35:21");
        assert_eq!(rows[0]["urls"][0], "https://example.com/travel");
    }

    #[test]
    fn search_validates_calendar_dates() {
        let (_dir, db) = setup();
        for flag in ["--since", "--until"] {
            for value in ["2018/09/30", "2019-02-29", "2018-09-30 12:00:00"] {
                let cli =
                    Cli::try_parse_from(["twarq", "search", "--db", &db, flag, value]).unwrap();
                assert!(run(cli, &mut Vec::new()).is_err());
            }
            run_cli(&["twarq", "search", "--db", &db, flag, "2020-02-29"]);
        }
    }

    #[test]
    fn search_filters() {
        let (_dir, db) = setup();

        let rows = jsonl(&run_cli(&[
            "twarq",
            "search",
            "--db",
            &db,
            "--reply-to",
            "@Carol",
        ]));
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0]["id"], "1002");

        let rows = jsonl(&run_cli(&[
            "twarq",
            "search",
            "--db",
            &db,
            "--mentions",
            "@Carol",
        ]));
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0]["id"], "1002");
        assert_eq!(rows[0]["deleted"], false);

        let rows = jsonl(&run_cli(&["twarq", "search", "--db", &db, "--has-media"]));
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0]["id"], "1001");

        // Deleted tweets are excluded unless asked for.
        let rows = jsonl(&run_cli(&["twarq", "search", "--db", &db, "過去"]));
        assert!(rows.is_empty());
        let rows = jsonl(&run_cli(&[
            "twarq",
            "search",
            "--db",
            &db,
            "--only-deleted",
        ]));
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0]["id"], "1003");

        let rows = jsonl(&run_cli(&[
            "twarq",
            "search",
            "--db",
            &db,
            "--since",
            "2018-09-25",
            "--until",
            "2018-09-25",
        ]));
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0]["id"], "1002");
    }

    #[test]
    fn search_matches_literal_keywords() {
        let (_dir, db) = setup();
        let conn = rusqlite::Connection::open(&db).unwrap();
        conn.execute("UPDATE tweets SET text = '50%_OFF!' WHERE id = '1001'", [])
            .unwrap();
        for keyword in ["%", "_", "50%_off!"] {
            let rows = jsonl(&run_cli(&["twarq", "search", "--db", &db, keyword]));
            assert_eq!(rows.len(), 1);
            assert_eq!(rows[0]["id"], "1001");
            assert!(run_cli(&["twarq", "search", "--db", &db, "--likes", keyword]).is_empty());
        }
    }

    #[test]
    fn search_likes() {
        let (_dir, db) = setup();

        // The same tweet liked from two accounts yields one row per account.
        let rows = jsonl(&run_cli(&[
            "twarq", "search", "--db", &db, "--likes", "旅行",
        ]));
        assert_eq!(rows.len(), 2);
        assert!(rows.iter().all(|r| r["tweet_id"] == "2001"));

        let rows = jsonl(&run_cli(&[
            "twarq",
            "search",
            "--db",
            &db,
            "--likes",
            "--account",
            "bob",
        ]));
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0]["url"], "https://x.com/i/web/status/2001");
    }

    #[test]
    fn query_applies_limit_cap() {
        let (_dir, db) = setup();

        let sql = "SELECT id FROM tweets ORDER BY id";
        let rows = jsonl(&run_cli(&["twarq", "query", "--db", &db, sql]));
        assert_eq!(rows.len(), 4);
        let rows = jsonl(&run_cli(&["twarq", "query", "--db", &db, sql, "-n", "1"]));
        assert_eq!(rows.len(), 1);
        let rows = jsonl(&run_cli(&["twarq", "query", "--db", &db, sql, "-n", "0"]));
        assert_eq!(rows.len(), 4);
    }

    #[test]
    fn query_stops_before_evaluating_the_next_row() {
        let (_dir, db) = setup();
        let sql = "SELECT 1 AS n UNION ALL SELECT json('invalid')";
        let rows = jsonl(&run_cli(&["twarq", "query", "--db", &db, sql, "-n", "1"]));
        assert_eq!(rows, [serde_json::json!({"n": 1})]);
    }

    #[test]
    fn json_requires_unique_column_names() {
        let (_dir, db) = setup();
        let sql = "SELECT 1 a, 2 a";
        for format in ["json", "jsonl"] {
            let cli =
                Cli::try_parse_from(["twarq", "query", "--db", &db, sql, "-f", format]).unwrap();
            assert!(
                run(cli, &mut Vec::new())
                    .unwrap_err()
                    .to_string()
                    .contains("AS")
            );
        }
        assert!(run_cli(&["twarq", "query", "--db", &db, sql, "-f", "table"]).contains("1  2"));
    }

    #[test]
    fn query_expands_json_lists() {
        let (_dir, db) = setup();

        let sql = "SELECT j.value AS tag, count(*) AS n
                   FROM tweets t, json_each(t.hashtags) j GROUP BY tag";
        let rows = jsonl(&run_cli(&["twarq", "query", "--db", &db, sql]));
        assert_eq!(rows, [serde_json::json!({"tag": "travel", "n": 1})]);
    }

    #[test]
    fn query_rejects_writes() {
        let (_dir, db) = setup();

        let copy = _dir.path().join("copy.db");
        for sql in [
            &format!("VACUUM INTO '{}'", copy.display()),
            "DELETE FROM tweets",
            "SELECT 1; DELETE FROM tweets",
            "CREATE TABLE x (a)",
            "ATTACH DATABASE ':memory:' AS other",
            "BEGIN",
            "PRAGMA case_sensitive_like = ON",
            "CREATE TEMP TABLE x (a)",
        ] {
            let cli = Cli::try_parse_from(["twarq", "query", "--db", &db, sql]).unwrap();
            assert!(run(cli, &mut Vec::new()).is_err(), "accepted: {sql}");
        }
        assert!(!copy.exists());
        let rows = jsonl(&run_cli(&[
            "twarq",
            "query",
            "--db",
            &db,
            "SELECT count(*) AS n FROM tweets",
        ]));
        assert_eq!(rows[0]["n"], 4);
    }

    #[test]
    fn reimport_refreshes_counts_and_keeps_deletions() {
        let (dir, db) = setup();
        for file in ["tweets.js", "deleted-tweets.js"] {
            let tweet = tweet_js("1001", "旅行", "Mon Sep 24 03:35:21 +0000 2018", "")
                .replace(r#""favorite_count": "2""#, r#""favorite_count": "8""#);
            let archive = make_archive(
                dir.path(),
                "update.zip",
                &[
                    ("account.js", account_js("111", "alice", "Alice")),
                    (file, format!("[{tweet}]")),
                ],
            );
            run_cli(&["twarq", "import", "--db", &db, archive.to_str().unwrap()]);
            let rows = jsonl(&run_cli(&[
                "twarq",
                "query",
                "--db",
                &db,
                "SELECT favorite_count, deleted FROM tweets WHERE id='1001'",
            ]));
            assert_eq!(rows[0]["favorite_count"], 8);
            assert_eq!(rows[0]["deleted"], file == "deleted-tweets.js");
        }
        let old = dir.path().join("alice.zip");
        run_cli(&["twarq", "import", "--db", &db, old.to_str().unwrap()]);
        assert!(
            run_cli(&["twarq", "search", "--db", &db, "--account", "alice", "旅行"]).is_empty()
        );
    }

    #[test]
    fn reimport_adds_no_duplicates() {
        let (dir, db) = setup();

        let alice = dir.path().join("alice.zip");
        run_cli(&["twarq", "import", "--db", &db, alice.to_str().unwrap()]);

        let rows = jsonl(&run_cli(&[
            "twarq",
            "query",
            "--db",
            &db,
            "SELECT count(*) AS n FROM tweets",
        ]));
        assert_eq!(rows[0]["n"], 4);
        let rows = jsonl(&run_cli(&[
            "twarq",
            "query",
            "--db",
            &db,
            "SELECT count(*) AS n FROM likes",
        ]));
        assert_eq!(rows[0]["n"], 3);
    }

    #[test]
    fn import_requires_nonempty_ids() {
        let (dir, db) = setup();
        let archive = make_archive(
            dir.path(),
            "invalid.zip",
            &[("account.js", account_js("", "unknown", ""))],
        );
        let cli = Cli::try_parse_from(["twarq", "import", "--db", &db, archive.to_str().unwrap()])
            .unwrap();
        assert!(run(cli, &mut Vec::new()).is_err());
        let archive = make_archive(
            dir.path(),
            "missing.zip",
            &[
                ("account.js", account_js("111", "alice", "Alice")),
                (
                    "tweets.js",
                    format!(
                        "[{}]",
                        tweet_js("", "missing", "Mon Sep 24 03:35:21 +0000 2018", "")
                    ),
                ),
                ("like.js", r#"[{"like":{}}]"#.into()),
                ("following.js", r#"[{"following":{}}]"#.into()),
                ("follower.js", r#"[{"follower":{}}]"#.into()),
            ],
        );
        run_cli(&["twarq", "import", "--db", &db, archive.to_str().unwrap()]);
        let sql = "SELECT id FROM tweets UNION ALL SELECT tweet_id FROM likes
                   UNION ALL SELECT following_id FROM following UNION ALL SELECT follower_id FROM followers";
        let rows = jsonl(&run_cli(&["twarq", "query", "--db", &db, sql]));
        assert!(rows.iter().all(|row| row["id"] != ""));
    }

    #[test]
    fn import_skips_malformed_rows_within_transaction() {
        // The whole archive imports in one transaction; a row whose
        // created_at cannot be parsed must be skipped without losing the rows
        // around it.
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("test.db").to_str().unwrap().to_string();
        let tweets = format!(
            "window.YTD.tweets.part0 = [ {}, {} ]",
            tweet_js("1201", "壊れた日付", "Mon Sep 24 03:35:21 +0900 2018", ""),
            tweet_js(
                "1202",
                "正常なツイート",
                "Mon Sep 24 04:00:00 +0000 2018",
                ""
            ),
        );
        let archive = make_archive(
            dir.path(),
            "carol.zip",
            &[
                ("data/account.js", account_js("333", "carol", "Carol")),
                ("data/tweets.js", tweets),
            ],
        );
        run_cli(&["twarq", "import", "--db", &db, archive.to_str().unwrap()]);

        let rows = jsonl(&run_cli(&[
            "twarq",
            "query",
            "--db",
            &db,
            "SELECT id FROM tweets",
        ]));
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0]["id"], "1202");
    }

    #[test]
    fn schema_lists_tables() {
        let (_dir, db) = setup();
        let output = run_cli(&["twarq", "schema", "--db", &db]);
        for table in ["accounts", "tweets", "likes", "followers", "following"] {
            assert!(output.contains(table), "missing {table} in:\n{output}");
        }
    }

    #[test]
    fn schema_json_is_one_document() {
        let (_dir, db) = setup();
        let output = run_cli(&["twarq", "schema", "--db", &db, "-f", "json"]);
        let schema: serde_json::Value = serde_json::from_str(&output).unwrap();
        assert_eq!(schema["columns"][0]["table_name"], "accounts");
        assert_eq!(schema["counts"][0]["rows"], 2);
    }

    #[test]
    fn table_escapes_control_characters() {
        let (_dir, db) = setup();
        let sql = "SELECT char(27) || 'test' || char(13) AS [a\tb]";
        let output = run_cli(&["twarq", "query", "--db", &db, sql, "-f", "table"]);
        assert_eq!(output, "a b\n------\n test\n");
    }

    #[test]
    fn table_format_aligns_columns() {
        let (_dir, db) = setup();
        let output = run_cli(&[
            "twarq",
            "query",
            "--db",
            &db,
            "SELECT username FROM accounts ORDER BY username",
            "-f",
            "table",
        ]);
        assert_eq!(output, "username\n--------\nalice\nbob\n");
    }

    #[test]
    fn mcp_serves_tools() {
        use rmcp::ServiceExt;
        use rmcp::model::CallToolRequestParams;

        let (_dir, db) = setup();
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        rt.block_on(async {
            let conn = query::open_read_only(Path::new(&db)).unwrap();
            let (client_io, server_io) = tokio::io::duplex(64 * 1024);
            let server = tokio::spawn(async move {
                let service = mcp::McpServer::new(conn).unwrap().serve(server_io).await.unwrap();
                service.waiting().await.unwrap();
            });
            let client = ().serve(client_io).await.unwrap();

            let tools = client.list_tools(None).await.unwrap();
            let mut names: Vec<&str> = tools.tools.iter().map(|t| t.name.as_ref()).collect();
            names.sort();
            assert_eq!(names, ["query", "schema", "search_likes", "search_tweets"]);

            let mut params = CallToolRequestParams::new("search_tweets");
            params.arguments = serde_json::json!({"keywords": ["旅行"], "account": "alice"})
                .as_object()
                .cloned();
            let result = client.call_tool(params).await.unwrap();
            assert_ne!(result.is_error, Some(true));
            let rows = jsonl(&result.content[0].as_text().unwrap().text);
            assert_eq!(rows.len(), 1);
            assert_eq!(rows[0]["id"], "1001");

            // Bad SQL must surface as a tool-level error the model can read,
            // not as an opaque protocol error.
            for sql in ["SELECT nope", "SELECT zeroblob(1048577)", "SELECT 'a' LIKE printf('%1025s', 'a')"] {
                let mut params = CallToolRequestParams::new("query");
                params.arguments = serde_json::json!({"sql": sql}).as_object().cloned();
                let result = client.call_tool(params).await.unwrap();
                assert_eq!(result.is_error, Some(true), "{sql}");
            }

            let mut params = CallToolRequestParams::new("query");
            params.arguments = serde_json::json!({
                "sql": "WITH RECURSIVE t(n) AS (VALUES(1) UNION ALL SELECT n+1 FROM t WHERE n < 1000000000) SELECT count(*) FROM t"
            }).as_object().cloned();
            let result = client.call_tool(params).await.unwrap();
            assert_eq!(result.is_error, Some(true));
            assert!(result.content[0].as_text().unwrap().text.contains("interrupted"));
            let result = client.call_tool(CallToolRequestParams::new("schema")).await.unwrap();
            assert_ne!(result.is_error, Some(true));

            client.cancel().await.unwrap();
            server.await.unwrap();
        });
    }

    #[test]
    fn mcp_rejects_public_listeners() {
        for addr in ["0.0.0.0:0", "[::]:0"] {
            let error = mcp::run_http(Path::new("missing.db"), addr.parse().unwrap()).unwrap_err();
            assert!(error.to_string().contains("loopback"));
        }
    }

    #[test]
    fn mcp_serves_tools_over_http() {
        use axum::body::{Body, to_bytes};
        use axum::http::Request;
        use tower::ServiceExt;

        let (_dir, db) = setup();
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        rt.block_on(async {
            let conn = query::open_read_only(Path::new(&db)).unwrap();
            let router = mcp::http_router(mcp::McpServer::new(conn).unwrap());

            let post = async |body: serde_json::Value| {
                let request = Request::post("/mcp")
                    .header("host", "127.0.0.1")
                    .header("content-type", "application/json")
                    .header("accept", "application/json, text/event-stream")
                    .body(Body::from(serde_json::to_vec(&body).unwrap()))
                    .unwrap();
                let response = router.clone().oneshot(request).await.unwrap();
                assert_eq!(response.status(), 200);
                let bytes = to_bytes(response.into_body(), usize::MAX).await.unwrap();
                serde_json::from_slice::<serde_json::Value>(&bytes).unwrap()
            };

            let response = post(serde_json::json!({
                "jsonrpc": "2.0", "id": 1, "method": "initialize",
                "params": {
                    "protocolVersion": "2025-06-18",
                    "capabilities": {},
                    "clientInfo": {"name": "test", "version": "0"},
                },
            }))
            .await;
            assert_eq!(response["result"]["serverInfo"]["name"], "twarq");

            let response = post(serde_json::json!({
                "jsonrpc": "2.0", "id": 2, "method": "tools/call",
                "params": {
                    "name": "search_likes",
                    "arguments": {"keywords": ["旅行"], "account": "bob"},
                },
            }))
            .await;
            let rows = jsonl(response["result"]["content"][0]["text"].as_str().unwrap());
            assert_eq!(rows.len(), 1);
            assert_eq!(rows[0]["tweet_id"], "2001");
        });
    }

    #[test]
    fn is_data_file_matches_parts() {
        use crate::import::is_data_file;
        assert!(is_data_file("tweets.js", "tweets"));
        assert!(is_data_file("tweets-part1.js", "tweets"));
        assert!(is_data_file("tweets-part12.js", "tweets"));
        assert!(!is_data_file("deleted-tweets.js", "tweets"));
        assert!(!is_data_file("tweets-part.js", "tweets"));
        assert!(!is_data_file("tweetsx.js", "tweets"));
        assert!(is_data_file("deleted-tweets.js", "deleted-tweets"));
    }
}
