#![cfg(feature = "bin")]
mod common;
use common::{create_test_space, mock_server};
use git_bot_feedback::{FileFilter, LinesChangedOnly, client::nearest_git_root};
use jiff::Timestamp;
use mockito::Matcher;
use tempfile::{NamedTempFile, TempDir, tempdir};

use clang_tools_manager::logger::try_init_logger;
use cpp_linter::rest_client::RestClient;
use std::{env, io::Write, path::Path};

#[derive(PartialEq, Default)]
enum EventType {
    #[default]
    Push,
    PullRequest,
}

#[derive(Default)]
struct TestParams {
    event_t: EventType,
    fail_serde_diff: bool,
    fail_serde_event_payload: bool,
    no_event_payload: bool,
}

const REPO: &str = "cpp-linter/test-cpp-linter-action";
const SHA: &str = "DEADBEEF";
const PR: u8 = 42;
const TOKEN: &str = "123456";
const RESET_RATE_LIMIT_HEADER: &str = "x-ratelimit-reset";
const REMAINING_RATE_LIMIT_HEADER: &str = "x-ratelimit-remaining";
const MALFORMED_RESPONSE_PAYLOAD: &str = "{\"message\":\"Resource not accessible by integration\"}";

async fn get_paginated_changes(lib_root: &Path, tmp_dir: &TempDir, test_params: &TestParams) {
    let repo_root = nearest_git_root(lib_root).unwrap_or_else(|| lib_root.to_path_buf());
    let mut event_payload = NamedTempFile::new_in(tmp_dir.path())
        .expect("Failed to spawn a tmp file for test event payload");
    unsafe {
        env::set_var("GITHUB_ACTIONS", "true");
        env::set_var("GITHUB_REPOSITORY", REPO);
        env::set_var("GITHUB_SHA", SHA);
        env::set_var("GITHUB_TOKEN", TOKEN);
        env::set_var("GITHUB_WORKSPACE", &repo_root);
        env::set_var("CI", "true");
        env::set_var(
            "GITHUB_EVENT_NAME",
            if test_params.event_t == EventType::Push {
                "push"
            } else {
                "pull_request"
            },
        );
        env::set_var(
            "GITHUB_EVENT_PATH",
            if test_params.no_event_payload {
                Path::new("no a file.txt")
            } else {
                event_payload.path()
            },
        );
    }
    if EventType::PullRequest == test_params.event_t
        && !test_params.fail_serde_event_payload
        && !test_params.no_event_payload
    {
        let payload = serde_json::json!({
            "pull_request": {
                "draft": false,
                "state": "open",
                "number": PR,
                "locked": false,
            }
        })
        .to_string();
        event_payload
            .write_all(payload.as_bytes())
            .expect("Failed to write data to test event payload file")
    }

    let reset_timestamp = (Timestamp::now().as_second() + 60).to_string();
    let asset_path = format!("{}/tests/paginated_changes", lib_root.to_str().unwrap());

    let mut server = mock_server().await;
    unsafe {
        env::set_var("GITHUB_API_URL", server.url());
    }
    try_init_logger();
    log::set_max_level(log::LevelFilter::Debug);
    let repo_root = nearest_git_root(lib_root).unwrap_or_else(|| lib_root.to_path_buf());
    let gh_client = RestClient::new(&repo_root);
    if test_params.fail_serde_event_payload || test_params.no_event_payload {
        assert!(gh_client.is_err());
        return;
    }
    let client = gh_client.unwrap();

    let mut mocks = vec![];
    let diff_end_point = format!(
        "/repos/{REPO}/{}",
        if EventType::PullRequest == test_params.event_t {
            format!("pulls/{PR}")
        } else {
            format!("commits/{SHA}")
        }
    );
    let pg_end_point = if test_params.event_t == EventType::Push {
        diff_end_point.clone()
    } else {
        format!("{diff_end_point}/files")
    };
    let pg_count = if test_params.fail_serde_diff { 1 } else { 2 };
    for pg in 1..=pg_count {
        let link = if pg == 1 {
            format!("<{}{pg_end_point}?page=2>; rel=\"next\"", server.url())
        } else {
            "".to_string()
        };
        let mut mock = server
            .mock("GET", pg_end_point.as_str())
            .match_header("Accept", "application/vnd.github.raw+json")
            .match_header("Authorization", format!("token {TOKEN}").as_str())
            .match_query(Matcher::UrlEncoded("page".to_string(), pg.to_string()))
            .with_header(REMAINING_RATE_LIMIT_HEADER, "50")
            .with_header(RESET_RATE_LIMIT_HEADER, reset_timestamp.as_str())
            .with_header("link", link.as_str());
        if test_params.fail_serde_diff {
            mock = mock.with_body(MALFORMED_RESPONSE_PAYLOAD);
        } else {
            mock = mock.with_body_from_file(format!(
                "{asset_path}/{}_files_pg{pg}.json",
                if test_params.event_t == EventType::Push {
                    "push"
                } else {
                    "pull_request"
                }
            ));
        }
        mocks.push(mock.create());
    }

    let file_filter = FileFilter::new(&[], &["cpp", "hpp"], None);
    let files = client
        .get_list_of_changed_files(&file_filter, &LinesChangedOnly::Off, &None::<String>, false)
        .await;
    match files {
        Err(e) => {
            if !test_params.fail_serde_diff {
                panic!("Failed to get changed files: {e:?}");
            }
        }
        Ok(files) => {
            assert_eq!(files.len(), 2);
            for file in files {
                assert!(
                    ["src/demo.cpp", "src/demo.hpp"].contains(
                        &file
                            .name
                            .as_path()
                            .to_str()
                            .expect("Failed to get file name from path")
                    )
                );
            }
        }
    }
    for mock in mocks {
        mock.assert();
    }
}

async fn test_get_changes(test_params: &TestParams) {
    let tmp_dir = create_test_space(false);
    let lib_root = env::current_dir().unwrap();
    get_paginated_changes(&lib_root, &tmp_dir, test_params).await;
    drop(tmp_dir);
}

#[tokio::test]
async fn nested_repo_root_normalizes_and_filters_changed_files() {
    let tmp_dir = tempdir().unwrap();
    let git_root = tmp_dir.path().join("checkout");
    let repo_root = git_root.join("member");
    std::fs::create_dir_all(git_root.join(".git")).unwrap();
    std::fs::create_dir_all(&repo_root).unwrap();

    let mut event_payload = NamedTempFile::new_in(tmp_dir.path()).unwrap();
    event_payload
        .write_all(br#"{"pull_request":{"draft":false,"state":"open","number":42,"locked":false}}"#)
        .unwrap();
    unsafe {
        env::set_var("GITHUB_ACTIONS", "true");
        env::set_var("GITHUB_REPOSITORY", REPO);
        env::set_var("GITHUB_SHA", SHA);
        env::set_var("GITHUB_TOKEN", TOKEN);
        env::set_var("GITHUB_WORKSPACE", &git_root);
        env::set_var("GITHUB_EVENT_NAME", "pull_request");
        env::set_var("GITHUB_EVENT_PATH", event_payload.path());
        env::set_var("CI", "true");
    }

    let mut server = mock_server().await;
    unsafe {
        env::set_var("GITHUB_API_URL", server.url());
    }
    let response = serde_json::json!([
        {
            "filename": "member/src/a.cpp",
            "changes": 2,
            "patch": "@@ -1 +1 @@\n-old\n+new"
        },
        {
            "filename": "member/build/ignored.cpp",
            "changes": 2,
            "patch": "@@ -1 +1 @@\n-old\n+new"
        },
        {
            "filename": "outside/src/b.cpp",
            "changes": 2,
            "patch": "@@ -1 +1 @@\n-old\n+new"
        }
    ]);
    let reset_timestamp = (Timestamp::now().as_second() + 60).to_string();
    let mock = server
        .mock("GET", format!("/repos/{REPO}/pulls/{PR}/files").as_str())
        .match_header("Accept", "application/vnd.github.raw+json")
        .match_header("Authorization", format!("token {TOKEN}").as_str())
        .match_query(Matcher::UrlEncoded("page".to_string(), "1".to_string()))
        .with_header(REMAINING_RATE_LIMIT_HEADER, "50")
        .with_header(RESET_RATE_LIMIT_HEADER, reset_timestamp.as_str())
        .with_body(response.to_string())
        .create();

    let client = RestClient::new(&repo_root).unwrap();
    let file_filter = FileFilter::new(&["build"], &["cpp"], None);
    let files = client
        .get_list_of_changed_files(&file_filter, &LinesChangedOnly::Off, &None::<String>, false)
        .await
        .unwrap();

    assert_eq!(files.len(), 1);
    assert_eq!(files[0].name, std::path::PathBuf::from("src/a.cpp"));
    mock.assert();
}

#[tokio::test]
async fn get_push_files_paginated() {
    test_get_changes(&TestParams::default()).await
}

#[tokio::test]
async fn get_pr_files_paginated() {
    test_get_changes(&TestParams {
        event_t: EventType::PullRequest,
        ..Default::default()
    })
    .await
}

#[tokio::test]
async fn fail_push_files_paginated() {
    test_get_changes(&TestParams {
        fail_serde_diff: true,
        ..Default::default()
    })
    .await
}

#[tokio::test]
async fn fail_pr_files_paginated() {
    test_get_changes(&TestParams {
        event_t: EventType::PullRequest,
        fail_serde_diff: true,
        ..Default::default()
    })
    .await
}

#[tokio::test]
async fn fail_event_payload() {
    test_get_changes(&TestParams {
        event_t: EventType::PullRequest,
        fail_serde_event_payload: true,
        ..Default::default()
    })
    .await
}

#[tokio::test]
async fn no_event_payload() {
    test_get_changes(&TestParams {
        event_t: EventType::PullRequest,
        no_event_payload: true,
        ..Default::default()
    })
    .await
}
