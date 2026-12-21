#![cfg(feature = "bin")]
use cpp_linter::rest_client::USER_OUTREACH;
use cpp_linter::run::run_main;
use cpp_linter::sarif::SARIF_VERSION;
use cpp_linter::{cli::ThreadComments, rest_client::COMMENT_MARKER};
use git_bot_feedback::LinesChangedOnly;
use jiff::Timestamp;
use mockito::Matcher;
use std::{env, fmt::Display, fs, io::Write, path::Path};
use tempfile::{NamedTempFile, TempDir};

mod common;
use common::{create_test_space, mock_server};

const SHA: &str = "01e2ebf010b949986fa3e6d6e81e7f7c8da90001";
const REPO: &str = "cpp-linter/test-cpp-linter-action";
const PR: i64 = 42;
const TOKEN: &str = "123456";
const MOCK_ASSETS_PATH: &str = "tests/comment_test_assets/";

const RESET_RATE_LIMIT_HEADER: &str = "x-ratelimit-reset";
const REMAINING_RATE_LIMIT_HEADER: &str = "x-ratelimit-remaining";

const SUMMARY_OUT_FILE_NAME: &str = "summary_output.md";
const SARIF_FILE_NAME: &str = "results/clang-tidy.sarif";
const CODE_QUALITY_FILE_NAME: &str = "results/gl-code-quality.json";

#[derive(PartialEq, Clone, Copy, Debug)]
enum EventType {
    Push,
    PullRequest,
}

impl Display for EventType {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Push => write!(f, "push"),
            Self::PullRequest => write!(f, "pull_request"),
        }
    }
}

struct TestParams {
    pub event_t: EventType,
    pub lines_changed_only: LinesChangedOnly,
    pub thread_comments: ThreadComments,
    pub no_lgtm: bool,
    pub force_lgtm: bool,
    pub is_fork: bool,
    pub fail_get_existing_comments: bool,
    pub fail_dismissal: bool,
    pub fail_posting: bool,
    pub bad_existing_comments: bool,
    pub relative_out_files: bool,
    pub gen_patch: bool,
}

impl Default for TestParams {
    fn default() -> Self {
        Self {
            event_t: EventType::Push,
            lines_changed_only: LinesChangedOnly::On,
            thread_comments: ThreadComments::On,
            no_lgtm: true,
            force_lgtm: false,
            is_fork: false,
            fail_get_existing_comments: false,
            fail_dismissal: false,
            fail_posting: false,
            bad_existing_comments: false,
            relative_out_files: false,
            gen_patch: false,
        }
    }
}

async fn setup(lib_root: &Path, tmp_dir: &TempDir, test_params: &TestParams) {
    let mut event_payload_path = NamedTempFile::new_in("./").unwrap();
    let tmp_out_file = NamedTempFile::new().unwrap();
    unsafe {
        env::set_var("GITHUB_ACTIONS", "true");
        env::set_var(
            "GITHUB_EVENT_NAME",
            test_params.event_t.to_string().as_str(),
        );
        env::set_var("GITHUB_OUTPUT", tmp_out_file.path());
        env::set_var("GITHUB_WORKSPACE", tmp_dir.path().to_str().unwrap());
        env::set_var("GITHUB_REPOSITORY", REPO);
        env::set_var("GITHUB_SHA", SHA);
        env::set_var("GITHUB_TOKEN", TOKEN);
        env::set_var("CI", "true");
        if test_params.event_t == EventType::PullRequest {
            let event_payload = serde_json::json!({
                "pull_request": {
                    "draft": false,
                    "state": "open",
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
            .to_string();
            event_payload_path
                .write_all(event_payload.as_bytes())
                .expect("Failed to create mock event payload.");
            env::set_var("GITHUB_EVENT_PATH", event_payload_path.path());
        }
    }

    let reset_timestamp = (Timestamp::now().as_second() + 60).to_string();
    let asset_path = format!("{}/{MOCK_ASSETS_PATH}", lib_root.to_str().unwrap());

    let mut server = mock_server().await;
    unsafe {
        env::set_var("GITHUB_API_URL", server.url());
    }
    let mut mocks = vec![];

    if test_params.lines_changed_only != LinesChangedOnly::Off {
        let (asset_prefix, diff_end_point) = if test_params.event_t == EventType::PullRequest {
            ("pr".to_string(), format!("pulls/{PR}/files"))
        } else {
            ("push".to_string(), format!("commits/{SHA}"))
        };
        mocks.push(
            server
                .mock("GET", format!("/repos/{REPO}/{diff_end_point}").as_str())
                .match_header("Accept", "application/vnd.github.raw+json")
                .match_header("Authorization", format!("token {TOKEN}").as_str())
                .match_query(Matcher::Any)
                .with_body_from_file(format!("{asset_path}{asset_prefix}_diff.json"))
                .with_header(REMAINING_RATE_LIMIT_HEADER, "50")
                .with_header(RESET_RATE_LIMIT_HEADER, reset_timestamp.as_str())
                .create(),
        );
    }
    if test_params.event_t == EventType::Push {
        let mut mock = server
            .mock(
                "GET",
                format!("/repos/{REPO}/commits/{SHA}/comments").as_str(),
            )
            .match_header("Accept", "application/vnd.github.raw+json")
            .match_header("Authorization", format!("token {TOKEN}").as_str())
            .match_body(Matcher::Any)
            .match_query(Matcher::UrlEncoded("page".to_string(), "1".to_string()))
            .with_header(REMAINING_RATE_LIMIT_HEADER, "50")
            .with_header(RESET_RATE_LIMIT_HEADER, reset_timestamp.as_str())
            .with_status(if test_params.fail_get_existing_comments {
                403
            } else {
                200
            });
        if test_params.bad_existing_comments {
            mock = mock.with_body(String::new());
        } else {
            mock = mock.with_body_from_file(format!("{asset_path}push_comments.json"));
        }
        mock = mock.create();
        mocks.push(mock);
    } else if !test_params.is_fork {
        let pr_endpoint = format!("/repos/{REPO}/issues/{PR}/comments");
        for pg in ["1", "2"] {
            let link = if pg == "1" {
                format!("<{}{pr_endpoint}?page=2>; rel=\"next\"", server.url())
            } else {
                "".to_string()
            };
            mocks.push(
                server
                    .mock("GET", pr_endpoint.as_str())
                    .match_header("Accept", "application/vnd.github.raw+json")
                    .match_header("Authorization", format!("token {TOKEN}").as_str())
                    .match_body(Matcher::Any)
                    .match_query(Matcher::UrlEncoded("page".to_string(), pg.to_string()))
                    .with_body_from_file(format!("{asset_path}pr_comments_pg{pg}.json"))
                    .with_header(REMAINING_RATE_LIMIT_HEADER, "50")
                    .with_header(RESET_RATE_LIMIT_HEADER, reset_timestamp.as_str())
                    .with_header("link", link.as_str())
                    .with_status(if test_params.fail_dismissal { 403 } else { 200 })
                    .create(),
            );
        }
    }
    let comment_url = format!(
        "/repos/{REPO}{}/comments/76453652",
        if test_params.event_t == EventType::PullRequest {
            "/issues"
        } else {
            ""
        }
    );

    if !test_params.fail_get_existing_comments
        && !test_params.bad_existing_comments
        && !test_params.is_fork
    {
        mocks.push(
            server
                .mock("DELETE", comment_url.as_str())
                .match_body(Matcher::Any)
                .match_header("Authorization", format!("token {TOKEN}").as_str())
                .with_status(if test_params.fail_dismissal { 403 } else { 200 })
                .with_header(REMAINING_RATE_LIMIT_HEADER, "50")
                .with_header(RESET_RATE_LIMIT_HEADER, reset_timestamp.as_str())
                .expect_at_least(1)
                .create(),
        );
    }

    let new_comment_match = Matcher::Regex(String::from(if test_params.force_lgtm {
        "## <img alt=\\\\\"✔\\\\\"[^>]+> cpp-linter passed"
    } else {
        "## <img alt=\\\\\"[⚠✖]\\\\\"[^>]+> cpp-linter found "
    }));

    let lgtm_allowed = !test_params.force_lgtm || !test_params.no_lgtm;

    if test_params.thread_comments == ThreadComments::Update && lgtm_allowed && !test_params.is_fork
    {
        mocks.push(
            server
                .mock("PATCH", comment_url.as_str())
                .match_body(new_comment_match.clone())
                .match_header("Authorization", format!("token {TOKEN}").as_str())
                .with_status(if test_params.fail_posting { 403 } else { 200 })
                .with_header(REMAINING_RATE_LIMIT_HEADER, "50")
                .with_header(RESET_RATE_LIMIT_HEADER, reset_timestamp.as_str())
                .create(),
        );
    }

    if test_params.thread_comments == ThreadComments::On
        && lgtm_allowed
        && !test_params.bad_existing_comments
        && !test_params.is_fork
    {
        mocks.push(
            server
                .mock(
                    "POST",
                    format!(
                        "/repos/{REPO}/{}/comments",
                        if test_params.event_t == EventType::PullRequest {
                            format!("issues/{PR}")
                        } else {
                            format!("commits/{SHA}")
                        }
                    )
                    .as_str(),
                )
                .match_body(new_comment_match)
                .match_header("Authorization", format!("token {TOKEN}").as_str())
                .with_header(REMAINING_RATE_LIMIT_HEADER, "50")
                .with_header(RESET_RATE_LIMIT_HEADER, reset_timestamp.as_str())
                .with_status(if test_params.fail_posting { 403 } else { 200 })
                .create(),
        );
    }

    if test_params.is_fork {
        mocks.push(
            server
                .mock(
                    "POST",
                    format!("/repos/{REPO}/issues/{PR}/comments").as_str(),
                )
                .expect(0)
                .create(),
        );
    }

    // A relative output path is resolved against the working directory (not the repo root).
    // `_out_dir` keeps the directory alive until the test ends.
    let (_out_dir, out_dir_path) = if test_params.relative_out_files {
        let out_dir = tempfile::tempdir_in("./").unwrap();
        let cwd = env::current_dir().unwrap();
        let relative = out_dir.path().strip_prefix(&cwd).unwrap().to_path_buf();
        (out_dir, relative)
    } else {
        let out_dir = tempfile::tempdir().unwrap();
        let path = out_dir.path().to_path_buf();
        (out_dir, path)
    };
    let summary_out_file_path = out_dir_path.join(SUMMARY_OUT_FILE_NAME);
    let sarif_file_path = out_dir_path.join(SARIF_FILE_NAME);
    let code_quality_file_path = out_dir_path.join(CODE_QUALITY_FILE_NAME);

    let mut args = vec![
        "cpp-linter".to_string(),
        "-v=debug".to_string(),
        format!("-V={}", env::var("CLANG_VERSION").unwrap_or_default()),
        format!("-l={}", test_params.lines_changed_only),
        "--ignore-tidy=src/some source.c".to_string(),
        "--ignore-format=src/some source.c".to_string(),
        format!("--thread-comments={}", test_params.thread_comments),
        format!("--no-lgtm={}", test_params.no_lgtm),
        // a relative database path is resolved against the working directory
        format!("-p={}", tmp_dir.path().join("build").to_str().unwrap()),
        "-i=build/**".to_string(),
        format!("--repo-root={}", tmp_dir.path().to_str().unwrap()),
        format!(
            "--summary-output-file={}",
            summary_out_file_path.to_str().unwrap()
        ),
        format!("--gen-patch={}", test_params.gen_patch),
        format!("--sarif-file={}", sarif_file_path.to_str().unwrap()),
        format!(
            "--code-quality-file={}",
            code_quality_file_path.to_str().unwrap()
        ),
    ];
    if test_params.force_lgtm {
        args.push("-e=c".to_string());
    }
    let result = run_main(args).await;
    match result {
        Ok(_) => {
            if test_params.bad_existing_comments {
                panic!("Expected failure but got success");
            }
        }
        Err(e) => {
            if !test_params.bad_existing_comments {
                panic!("Expected success but got failure: {e}");
            }
        }
    }
    for mock in mocks {
        mock.assert();
    }

    // Read the GITHUB_OUTPUT file to check for the patch path
    let output_vars = fs::read_to_string(tmp_out_file.path()).unwrap();
    let patch_path_from_output = output_vars
        .lines()
        .find(|line| line.starts_with("fix-patch-path="))
        .map(|line| {
            line.trim_start_matches("fix-patch-path=")
                .trim()
                .to_string()
        });
    let patch_written = patch_path_from_output
        .as_deref()
        .is_some_and(|p| fs::metadata(p).is_ok_and(|meta| meta.len() > 0));
    if test_params.gen_patch
        && let patch_path_from_output = patch_path_from_output.unwrap()
    {
        // verify patch path exists and print its content
        println!("Patch path from GITHUB_OUTPUT: {patch_path_from_output}");
        let patch_path = Path::new(&patch_path_from_output);
        assert!(
            patch_path.exists(),
            "Patch file does not exist at expected path."
        );

        let apply_patch_status = std::process::Command::new("git")
            .arg("apply")
            .arg(patch_path)
            .current_dir(tmp_dir.path())
            .status()
            .expect("Failed to execute `git apply` command.");
        assert!(apply_patch_status.success());
    }

    let summary_content = std::fs::read_to_string(&summary_out_file_path).unwrap();
    assert!(summary_content.contains(COMMENT_MARKER));
    assert!(summary_content.contains(USER_OUTREACH));
    // the report points to the patch exactly when this run wrote one
    assert_eq!(
        summary_content.contains("`fix-patch-path`"),
        patch_written,
        "{summary_content}"
    );

    // verify the SARIF log has 1 result per clang-tidy concern
    let tidy_checks_failed = output_vars
        .lines()
        .find_map(|line| line.strip_prefix("clang-tidy-checks-failed="))
        .expect("clang-tidy-checks-failed output variable not found")
        .trim()
        .parse::<usize>()
        .unwrap();
    let sarif: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(&sarif_file_path).unwrap()).unwrap();
    assert_eq!(sarif["version"], SARIF_VERSION);
    let schema: serde_json::Value =
        serde_json::from_str(include_str!("sarif-schema-2.1.0.json")).unwrap();
    // the JSON Schema draft is detected from the schema's own `$schema` keyword
    let validator = jsonschema::validator_for(&schema).unwrap();
    let errors = validator
        .iter_errors(&sarif)
        .map(|e| format!("{} at {}", e, e.instance_path()))
        .collect::<Vec<_>>();
    assert!(
        errors.is_empty(),
        "SARIF log is not schema-valid: {errors:#?}"
    );
    let run = &sarif["runs"][0];
    assert_eq!(run["tool"]["driver"]["name"], "clang-tidy");
    let results = run["results"].as_array().unwrap();
    assert_eq!(results.len(), tidy_checks_failed);
    for result in results {
        let rule_index = result["ruleIndex"].as_u64().unwrap() as usize;
        assert_eq!(
            run["tool"]["driver"]["rules"][rule_index]["id"],
            result["ruleId"]
        );
        let uri = result["locations"][0]["physicalLocation"]["artifactLocation"]["uri"]
            .as_str()
            .unwrap();
        assert!(!uri.contains(' '), "URI should be percent-encoded: {uri}");
    }

    // verify the Code Quality report has 1 issue per clang-tidy concern,
    // and clang-format issues for each file that is not formatted
    let format_checks_failed = output_vars
        .lines()
        .find_map(|line| line.strip_prefix("clang-format-checks-failed="))
        .expect("clang-format-checks-failed output variable not found")
        .trim()
        .parse::<usize>()
        .unwrap();
    let code_quality: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(&code_quality_file_path).unwrap()).unwrap();
    let issues = code_quality.as_array().unwrap();
    let (format_issues, tidy_issues): (Vec<_>, Vec<_>) = issues
        .iter()
        .partition(|issue| issue["check_name"] == "clang-format");
    assert_eq!(tidy_issues.len(), tidy_checks_failed);
    let mut format_paths = format_issues
        .iter()
        .map(|issue| issue["location"]["path"].as_str().unwrap())
        .collect::<Vec<_>>();
    format_paths.dedup();
    assert_eq!(format_paths.len(), format_checks_failed);
    for issue in issues {
        let path = issue["location"]["path"].as_str().unwrap();
        assert!(Path::new(path).is_relative(), "{path} is not relative");
        assert!(
            tmp_dir.path().join(path).is_file(),
            "{path} is not relative to the repo root"
        );
        assert!(issue["location"]["lines"]["begin"].as_u64().unwrap() >= 1);
    }
}

async fn test_comment(test_params: &TestParams) {
    let tmp_dir = create_test_space(true);
    let lib_root = env::current_dir().unwrap();
    setup(&lib_root, &tmp_dir, test_params).await;
    drop(tmp_dir);
}

#[tokio::test]
async fn new_push_all_lines() {
    test_comment(&TestParams {
        lines_changed_only: LinesChangedOnly::Off,
        no_lgtm: false,
        gen_patch: true,
        ..Default::default()
    })
    .await;
}

#[tokio::test]
async fn new_push_changed_lines() {
    test_comment(&TestParams {
        no_lgtm: false,
        gen_patch: true,
        ..Default::default()
    })
    .await;
}

#[tokio::test]
async fn new_pr_all_lines() {
    test_comment(&TestParams {
        event_t: EventType::PullRequest,
        lines_changed_only: LinesChangedOnly::Off,
        no_lgtm: false,
        ..Default::default()
    })
    .await;
}

#[tokio::test]
async fn new_pr_changed_lines() {
    test_comment(&TestParams {
        event_t: EventType::PullRequest,
        no_lgtm: false,
        ..Default::default()
    })
    .await;
}

#[tokio::test]
async fn update_push_all_lines() {
    test_comment(&TestParams {
        lines_changed_only: LinesChangedOnly::Off,
        thread_comments: ThreadComments::Update,
        no_lgtm: false,
        ..Default::default()
    })
    .await;
}

#[tokio::test]
async fn update_push_changed_lines() {
    test_comment(&TestParams {
        thread_comments: ThreadComments::Update,
        no_lgtm: false,
        ..Default::default()
    })
    .await;
}

#[tokio::test]
async fn update_pr_all_lines() {
    test_comment(&TestParams {
        event_t: EventType::PullRequest,
        lines_changed_only: LinesChangedOnly::Off,
        thread_comments: ThreadComments::Update,
        no_lgtm: false,
        ..Default::default()
    })
    .await;
}

#[tokio::test]
async fn update_pr_changed_lines() {
    test_comment(&TestParams {
        event_t: EventType::PullRequest,
        thread_comments: ThreadComments::Update,
        no_lgtm: false,
        ..Default::default()
    })
    .await;
}

#[tokio::test]
async fn new_push_no_lgtm() {
    test_comment(&TestParams {
        lines_changed_only: LinesChangedOnly::Off,
        force_lgtm: true,
        ..Default::default()
    })
    .await;
}

#[tokio::test]
async fn update_push_no_lgtm() {
    test_comment(&TestParams {
        lines_changed_only: LinesChangedOnly::Off,
        thread_comments: ThreadComments::Update,
        force_lgtm: true,
        ..Default::default()
    })
    .await;
}

#[tokio::test]
async fn new_pr_no_lgtm() {
    test_comment(&TestParams {
        event_t: EventType::PullRequest,
        lines_changed_only: LinesChangedOnly::Off,
        force_lgtm: true,
        ..Default::default()
    })
    .await;
}

#[tokio::test]
async fn update_pr_no_lgtm() {
    test_comment(&TestParams {
        event_t: EventType::PullRequest,
        lines_changed_only: LinesChangedOnly::Off,
        thread_comments: ThreadComments::Update,
        force_lgtm: true,
        ..Default::default()
    })
    .await;
}

#[tokio::test]
async fn fail_get_existing_comments() {
    test_comment(&TestParams {
        lines_changed_only: LinesChangedOnly::Diff,
        fail_get_existing_comments: true,
        ..Default::default()
    })
    .await;
}

#[tokio::test]
async fn fail_dismissal() {
    test_comment(&TestParams {
        lines_changed_only: LinesChangedOnly::Diff,
        fail_dismissal: true,
        ..Default::default()
    })
    .await;
}

#[tokio::test]
async fn fail_posting() {
    test_comment(&TestParams {
        lines_changed_only: LinesChangedOnly::Diff,
        fail_posting: true,
        ..Default::default()
    })
    .await;
}

#[tokio::test]
async fn bad_existing_comments() {
    test_comment(&TestParams {
        bad_existing_comments: true,
        force_lgtm: true,
        ..Default::default()
    })
    .await;
}

#[tokio::test]
async fn relative_out_files() {
    test_comment(&TestParams {
        relative_out_files: true,
        ..Default::default()
    })
    .await;
}

#[tokio::test]
async fn new_pr_fork() {
    test_comment(&TestParams {
        event_t: EventType::PullRequest,
        is_fork: true,
        ..Default::default()
    })
    .await;
}

#[tokio::test]
async fn update_pr_fork() {
    test_comment(&TestParams {
        event_t: EventType::PullRequest,
        thread_comments: ThreadComments::Update,
        is_fork: true,
        ..Default::default()
    })
    .await;
}
