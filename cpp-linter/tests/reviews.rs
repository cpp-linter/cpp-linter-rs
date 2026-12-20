#![cfg(feature = "bin")]
use cpp_linter::{
    rest_client::{COMMENT_MARKER, USER_OUTREACH},
    run::run_main,
};
use git_bot_feedback::LinesChangedOnly;
use jiff::Timestamp;
use mockito::Matcher;
use serde_json::json;
use std::{
    env,
    io::Write,
    path::Path,
    sync::{Arc, Mutex},
};
use tempfile::{NamedTempFile, TempDir};

mod common;
use common::{create_test_space, mock_server};

const SHA: &str = "8d68756375e0483c7ac2b4d6bbbece420dbbb495";
const REPO: &str = "cpp-linter/test-cpp-linter-action";
const PR: i64 = 27;
const TOKEN: &str = "123456";
const MOCK_ASSETS_PATH: &str = "tests/reviews_test_assets/";

const RESET_RATE_LIMIT_HEADER: &str = "x-ratelimit-reset";
const REMAINING_RATE_LIMIT_HEADER: &str = "x-ratelimit-remaining";

struct TestParams {
    pub lines_changed_only: LinesChangedOnly,
    pub pr_review: bool,
    pub passive_reviews: bool,
    pub no_lgtm: bool,
    pub force_lgtm: bool,
    pub summary_only: bool,
    pub pr_state: String,
    pub pr_draft: bool,
    pub is_fork: bool,
    pub fail_dismissal: bool,
    pub fail_get_existing_reviews: bool,
    pub fail_posting: bool,
    pub bad_pr_info: bool,
    pub bad_existing_reviews: bool,
    /// A GraphQL response listing review threads from a previous run.
    pub previous_review: Option<String>,
}

impl Default for TestParams {
    fn default() -> Self {
        Self {
            lines_changed_only: LinesChangedOnly::On,
            pr_review: true,
            passive_reviews: false,
            no_lgtm: true,
            force_lgtm: false,
            summary_only: false,
            pr_state: "open".to_string(),
            pr_draft: false,
            is_fork: false,
            fail_dismissal: false,
            fail_get_existing_reviews: false,
            fail_posting: false,
            bad_pr_info: false,
            bad_existing_reviews: false,
            previous_review: None,
        }
    }
}

/// Returns the body of the posted PR review (if any).
async fn setup(lib_root: &Path, tmp_dir: &TempDir, test_params: &TestParams) -> Option<String> {
    let mut event_payload_path = NamedTempFile::new_in("./").unwrap();
    let event_payload = if test_params.bad_pr_info {
        "".to_string()
    } else {
        serde_json::json!({
            "pull_request": {
                "draft": test_params.pr_draft,
                "state": test_params.pr_state,
                "number": PR,
                "locked": false,
                "head": {
                    "repo": {
                        "id": if test_params.is_fork { 200 } else { 100 },
                        "full_name": if test_params.is_fork { "fork/repo" } else { REPO },
                    }
                },
                "base": {
                    "repo": {
                        "id": 100,
                        "full_name": REPO,
                    }
                }
            }
        })
        .to_string()
    };
    event_payload_path
        .write_all(event_payload.as_bytes())
        .expect("Failed to create mock event payload.");
    let tmp_out = NamedTempFile::new().unwrap();
    unsafe {
        env::set_var("GITHUB_ACTIONS", "true");
        env::set_var("GITHUB_WORKSPACE", tmp_dir.path().to_str().unwrap());
        env::set_var("GITHUB_OUTPUT", tmp_out.path());
        env::set_var("GITHUB_EVENT_NAME", "pull_request");
        env::set_var("GITHUB_REPOSITORY", REPO);
        env::set_var("GITHUB_SHA", SHA);
        env::set_var("GITHUB_TOKEN", TOKEN);
        env::set_var("CI", "true");
        if test_params.summary_only {
            // the value is case-insensitive
            env::set_var("CPP_LINTER_PR_REVIEW_SUMMARY_ONLY", "True");
        }
        env::set_var("GITHUB_EVENT_PATH", event_payload_path.path());
    }
    let clang_version = env::var("CLANG_VERSION").unwrap_or("".to_string());
    let reset_timestamp = (Timestamp::now().as_second() + 60).to_string();
    let asset_path = format!("{}/{MOCK_ASSETS_PATH}", lib_root.to_str().unwrap());

    let mut server = mock_server().await;
    unsafe {
        env::set_var("GITHUB_API_URL", server.url());
        env::set_var("GITHUB_GRAPHQL_URL", format!("{}/graphql", server.url()));
    }
    let mut mocks = vec![];

    if !test_params.bad_pr_info {
        let pr_endpoint = format!("/repos/{REPO}/pulls/{PR}");
        mocks.push(
            server
                .mock("GET", format!("{pr_endpoint}/files").as_str())
                .match_header("Accept", "application/vnd.github.raw+json")
                .match_header("Authorization", format!("token {TOKEN}").as_str())
                .match_query(Matcher::Any)
                .with_body_from_file(format!("{asset_path}pr_27.json"))
                .with_header(REMAINING_RATE_LIMIT_HEADER, "50")
                .with_header(RESET_RATE_LIMIT_HEADER, reset_timestamp.as_str())
                .create(),
        );
    }

    let reviews_endpoint = format!("/repos/{REPO}/pulls/{PR}/reviews");

    // Existing reviews are left alone on a draft PR (as on a closed one).
    if test_params.pr_state != "closed"
        && !test_params.pr_draft
        && !test_params.bad_pr_info
        && !test_params.is_fork
    {
        let mut mock = server
            .mock("GET", reviews_endpoint.as_str())
            .match_header("Accept", "application/vnd.github.raw+json")
            .match_header("Authorization", format!("token {TOKEN}").as_str())
            .match_body(Matcher::Any)
            .match_query(Matcher::UrlEncoded("page".to_string(), "1".to_string()))
            .with_header(REMAINING_RATE_LIMIT_HEADER, "50")
            .with_header(RESET_RATE_LIMIT_HEADER, reset_timestamp.as_str())
            .with_status(if test_params.fail_get_existing_reviews {
                403
            } else {
                200
            });
        if test_params.bad_existing_reviews {
            mock = mock.with_body(String::new()).create();
        } else {
            mock = mock
                .with_body_from_file(format!("{asset_path}pr_reviews.json"))
                .create()
        }
        mocks.push(mock);
    }
    if let Some(previous_review) = &test_params.previous_review {
        mocks.push(
            server
                .mock("POST", "/graphql")
                .match_body(Matcher::Regex("reviewThreads".to_string()))
                .match_header("Authorization", format!("token {TOKEN}").as_str())
                .with_header(REMAINING_RATE_LIMIT_HEADER, "50")
                .with_header(RESET_RATE_LIMIT_HEADER, reset_timestamp.as_str())
                .with_body(previous_review)
                .create(),
        );
    } else if !test_params.fail_get_existing_reviews
        && !test_params.bad_existing_reviews
        && test_params.pr_state != "closed"
        && !test_params.pr_draft
        && !test_params.bad_pr_info
        && !test_params.is_fork
    {
        // the previous review is outdated (not reused), so it gets dismissed
        mocks.push(
            server
                .mock(
                    "PUT",
                    format!("{reviews_endpoint}/1807607546/dismissals").as_str(),
                )
                .match_body(r#"{"event":"DISMISS","message":"outdated review"}"#)
                .match_header("Authorization", format!("token {TOKEN}").as_str())
                .with_header(REMAINING_RATE_LIMIT_HEADER, "50")
                .with_header(RESET_RATE_LIMIT_HEADER, reset_timestamp.as_str())
                .with_status(if test_params.fail_dismissal { 403 } else { 200 })
                .create(),
        );
    }

    let posted_review = Arc::new(Mutex::new(None));
    let lgtm_allowed = !test_params.force_lgtm || !test_params.no_lgtm;
    if test_params.previous_review.is_some() || test_params.is_fork {
        // all suggestions were reused (or is_fork), so a new review is not posted
        mocks.push(
            server
                .mock("POST", reviews_endpoint.as_str())
                .expect(0)
                .create(),
        );
    } else if lgtm_allowed
        && !test_params.pr_draft
        && test_params.pr_state == "open"
        && !test_params.bad_pr_info
    {
        let review_reaction = if test_params.passive_reviews {
            "COMMENT"
        } else if test_params.force_lgtm {
            "APPROVE"
        } else {
            "REQUEST_CHANGES"
        };
        let tool_summary = {
            if !test_params.pr_review || test_params.lines_changed_only == LinesChangedOnly::On {
                // results can be non-deterministic because different clang-versions output different diagnostic/changes
                ".*" // match anything
            } else if test_params.force_lgtm {
                ".*No issues in this diff.*"
            } else if test_params.summary_only {
                ".*The full patch of fixes.*"
            } else {
                ".*A patch of fixes outside the diff.*"
            }
        };
        let review_summary = format!(
            "{}## <img [^>]+> cpp-linter review{tool_summary}{}",
            regex::escape(format!("{}", COMMENT_MARKER.escape_default()).as_str()),
            regex::escape(format!("{}", USER_OUTREACH.escape_default()).as_str()),
        );
        let expected_review_payload = format!(
            "\\{{\"event\":\"{review_reaction}\",\"body\":\"{review_summary}\",\"comments\":\\[{}\\]}}",
            if test_params.force_lgtm || test_params.summary_only {
                ""
            } else {
                ".+"
            }
        );
        let captured = posted_review.clone();
        mocks.push(
            server
                .mock("POST", reviews_endpoint.as_str())
                .match_body(Matcher::Regex(expected_review_payload))
                .with_body_from_request(move |req| {
                    *captured.lock().unwrap() = Some(req.utf8_lossy_body().unwrap().to_string());
                    vec![]
                })
                .match_header("Authorization", format!("token {TOKEN}").as_str())
                .with_header(REMAINING_RATE_LIMIT_HEADER, "50")
                .with_header(RESET_RATE_LIMIT_HEADER, reset_timestamp.as_str())
                .with_status(if test_params.fail_posting { 403 } else { 200 })
                .create(),
        );
    } else if !lgtm_allowed && test_params.pr_state == "open" && !test_params.bad_pr_info {
        // `--no-lgtm` means an approving review is not posted at all
        mocks.push(
            server
                .mock("POST", reviews_endpoint.as_str())
                .expect(0)
                .create(),
        );
    }

    let mut format_ignore = "**/*.c".to_string();
    let mut tidy_ignore = format_ignore.clone();
    if test_params.force_lgtm {
        format_ignore.push_str("|**/*.cpp|**/*.h");
        tidy_ignore.push_str("|**/*.hpp");
    }
    let summary_dir = TempDir::new().unwrap();
    let summary_file = summary_dir.path().join("summary.md");
    let mut args = vec![
        "cpp-linter".to_string(),
        "-v=debug".to_string(),
        format!("-V={}", clang_version),
        format!("-l={}", test_params.lines_changed_only),
        format!("--ignore-tidy={}", tidy_ignore),
        format!("--ignore-format={}", format_ignore),
        format!("--pr-review={}", test_params.pr_review),
        format!("--passive-reviews={}", test_params.passive_reviews),
        format!("--no-lgtm={}", test_params.no_lgtm),
        // a relative database path is resolved against the working directory
        format!("-p={}", tmp_dir.path().join("build").to_str().unwrap()),
        "-i=build/**".to_string(),
        format!("--repo-root={}", tmp_dir.path().to_str().unwrap()),
        format!("--summary-output-file={}", summary_file.to_str().unwrap()),
    ];
    if test_params.force_lgtm {
        if test_params.pr_review {
            // only use a check that doesn't trigger concern on test assets
            args.push("--tidy-checks=-*,bugprone-infinite-loop".to_string());
            // explicitly disable formatting using `DisableFormat: true`
            args.push("--style={DisableFormat: true}".to_string());
        }
    } else {
        // use default --tidy-checks value
        args.push("--style=file".to_string()); // use .clang-format file
    }
    match run_main(args).await {
        Ok(_) => {
            if test_params.bad_existing_reviews || test_params.bad_pr_info {
                panic!("Expected failure, but it succeeded");
            }
        }
        Err(e) => {
            if !test_params.bad_existing_reviews && !test_params.bad_pr_info {
                panic!("Failed unexpectedly: {e:?}");
            }
        }
    }
    for mock in mocks {
        mock.assert();
    }
    if !test_params.bad_pr_info {
        // the summary is written even when the review could not be posted
        let summary = std::fs::read_to_string(&summary_file).unwrap();
        assert!(summary.contains("cpp-linter"), "{summary}");
    }
    posted_review.lock().unwrap().take()
}

async fn test_review(test_params: &TestParams) -> Option<String> {
    let tmp_dir = create_test_space(true);
    let lib_root = env::current_dir().unwrap();
    let posted_review = setup(&lib_root, &tmp_dir, test_params).await;
    drop(tmp_dir);
    posted_review
}

/// Make a GraphQL response that lists the comments of a `posted_review`
/// as unresolved review threads of the first review in pr_reviews.json.
fn as_previous_review(posted_review: &str) -> String {
    let review: serde_json::Value = serde_json::from_str(posted_review).unwrap();
    let existing_reviews: serde_json::Value = serde_json::from_str(
        &std::fs::read_to_string(format!("{MOCK_ASSETS_PATH}pr_reviews.json")).unwrap(),
    )
    .unwrap();
    let review_id = &existing_reviews[0]["node_id"];
    let threads = review["comments"]
        .as_array()
        .unwrap()
        .iter()
        .enumerate()
        .map(|(i, comment)| {
            json!({
                "id": format!("thread_{i}"),
                "isResolved": false,
                "isCollapsed": false,
                "comments": {
                    "nodes": [{
                        "id": format!("comment_{i}"),
                        "body": comment["body"],
                        "path": comment["path"],
                        "line": comment["line"],
                        "startLine": comment["start_line"],
                        "originalLine": comment["line"],
                        "originalStartLine": comment["start_line"],
                        "pullRequestReview": {"id": review_id, "isMinimized": false},
                    }],
                    "pageInfo": {"hasNextPage": false, "endCursor": null},
                },
            })
        })
        .collect::<Vec<_>>();
    assert!(!threads.is_empty());
    json!({
        "data": {"repository": {"pullRequest": {"reviewThreads": {
            "nodes": threads,
            "pageInfo": {"hasNextPage": false, "endCursor": null},
        }}}}
    })
    .to_string()
}

#[tokio::test]
async fn all_lines() {
    test_review(&TestParams {
        lines_changed_only: LinesChangedOnly::Off,
        ..Default::default()
    })
    .await;
}

#[tokio::test]
async fn changed_lines() {
    test_review(&TestParams::default()).await;
}

#[tokio::test]
async fn all_lines_passive() {
    test_review(&TestParams {
        lines_changed_only: LinesChangedOnly::Off,
        passive_reviews: true,
        ..Default::default()
    })
    .await;
}

#[tokio::test]
async fn changed_lines_passive() {
    test_review(&TestParams {
        passive_reviews: true,
        ..Default::default()
    })
    .await;
}

#[tokio::test]
async fn summary_only() {
    test_review(&TestParams {
        lines_changed_only: LinesChangedOnly::Off,
        summary_only: true,
        ..Default::default()
    })
    .await;
}

#[tokio::test]
async fn lgtm() {
    test_review(&TestParams {
        lines_changed_only: LinesChangedOnly::Off,
        no_lgtm: false,
        force_lgtm: true,
        ..Default::default()
    })
    .await;
}

#[tokio::test]
async fn lgtm_passive() {
    test_review(&TestParams {
        lines_changed_only: LinesChangedOnly::Off,
        no_lgtm: false,
        force_lgtm: true,
        passive_reviews: true,
        ..Default::default()
    })
    .await;
}

#[tokio::test]
async fn no_lgtm() {
    test_review(&TestParams {
        lines_changed_only: LinesChangedOnly::Off,
        force_lgtm: true,
        ..Default::default()
    })
    .await;
}

#[tokio::test]
async fn is_draft() {
    test_review(&TestParams {
        pr_draft: true,
        ..Default::default()
    })
    .await;
}

#[tokio::test]
async fn is_closed() {
    test_review(&TestParams {
        pr_state: "closed".to_string(),
        ..Default::default()
    })
    .await;
}

#[tokio::test]
async fn fail_posting() {
    test_review(&TestParams {
        lines_changed_only: LinesChangedOnly::Off,
        fail_posting: true,
        ..Default::default()
    })
    .await;
}

#[tokio::test]
async fn fail_dismissal() {
    test_review(&TestParams {
        lines_changed_only: LinesChangedOnly::Off,
        fail_dismissal: true,
        ..Default::default()
    })
    .await;
}

#[tokio::test]
async fn fail_get_existing_reviews() {
    test_review(&TestParams {
        lines_changed_only: LinesChangedOnly::Off,
        fail_get_existing_reviews: true,
        ..Default::default()
    })
    .await;
}

#[tokio::test]
async fn bad_existing_reviews() {
    test_review(&TestParams {
        lines_changed_only: LinesChangedOnly::Off,
        force_lgtm: true,
        bad_existing_reviews: true,
        ..Default::default()
    })
    .await;
}

#[tokio::test]
async fn bad_pr_info() {
    test_review(&TestParams {
        lines_changed_only: LinesChangedOnly::Off,
        force_lgtm: true,
        bad_pr_info: true,
        ..Default::default()
    })
    .await;
}

#[tokio::test]
async fn all_suggestions_reused() {
    let posted_review = test_review(&TestParams {
        lines_changed_only: LinesChangedOnly::Off,
        ..Default::default()
    })
    .await
    .expect("Expected a PR review to be posted");
    test_review(&TestParams {
        lines_changed_only: LinesChangedOnly::Off,
        previous_review: Some(as_previous_review(&posted_review)),
        ..Default::default()
    })
    .await;
}

#[tokio::test]
async fn is_fork() {
    assert!(
        test_review(&TestParams {
            is_fork: true,
            ..Default::default()
        })
        .await
        .is_none()
    );
}
