use std::collections::BTreeMap;

use anyhow::{Context, Result, bail};
use base64::prelude::{BASE64_STANDARD, Engine};
use serde::Deserialize;
use serde_json::json;

use crate::config::Config;

pub struct Profile {
    /// The avatar as a data URL: GitHub's image proxy blocks external URLs inside SVGs.
    pub avatar: String,
    /// Share of code in public repositories, largest first.
    pub languages: Vec<(String, f64)>,
}

const QUERY: &str = "query($login: String!, $cursor: String) { user(login: $login) { avatarUrl(size: 256)
  repositories(first: 100, after: $cursor, ownerAffiliations: OWNER, isFork: false, privacy: PUBLIC) {
    nodes { name languages(first: 30) { edges { size node { name } } } }
    pageInfo { hasNextPage endCursor } } } }";

#[derive(Deserialize)]
struct Reply {
    data: Option<ReplyData>,
    errors: Option<serde_json::Value>,
}

#[derive(Deserialize)]
struct ReplyData {
    user: Option<User>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct User {
    avatar_url: String,
    repositories: Repositories,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Repositories {
    nodes: Vec<Repository>,
    page_info: PageInfo,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct PageInfo {
    has_next_page: bool,
    end_cursor: Option<String>,
}

#[derive(Deserialize)]
struct Repository {
    name: String,
    languages: Languages,
}

#[derive(Deserialize)]
struct Languages {
    edges: Vec<LanguageEdge>,
}

#[derive(Deserialize)]
struct LanguageEdge {
    size: u64,
    node: Language,
}

#[derive(Deserialize)]
struct Language {
    name: String,
}

fn query(login: &str, cursor: Option<&str>, token: &str) -> Result<User> {
    let reply: Reply = ureq::post("https://api.github.com/graphql")
        .header("authorization", &format!("bearer {token}"))
        .header("user-agent", "github-readme")
        .send_json(json!({ "query": QUERY, "variables": { "login": login, "cursor": cursor } }))?
        .body_mut()
        .read_json()?;
    if let Some(errors) = reply.errors {
        bail!("GitHub API error: {errors}");
    }
    reply.data.and_then(|data| data.user).with_context(|| format!("no GitHub user {login}"))
}

fn fetch_avatar(url: &str) -> Result<String> {
    let mut response = ureq::get(url).call()?;
    let mime = response.body().mime_type().unwrap_or("image/png").to_owned();
    Ok(format!("data:{mime};base64,{}", BASE64_STANDARD.encode(response.body_mut().read_to_vec()?)))
}

pub fn fetch(config: &Config, token: &str) -> Result<Profile> {
    let mut sizes = BTreeMap::<String, u64>::new();
    let mut cursor = None;
    let avatar_url = loop {
        let user = query(&config.login, cursor.as_deref(), token)?;
        for repository in user.repositories.nodes {
            if config.exclude_repos.contains(&repository.name) {
                continue;
            }
            for LanguageEdge { size, node } in repository.languages.edges {
                if !config.exclude_languages.iter().any(|excluded| excluded.eq_ignore_ascii_case(&node.name)) {
                    *sizes.entry(node.name).or_default() += size;
                }
            }
        }
        if !user.repositories.page_info.has_next_page {
            break user.avatar_url;
        }
        cursor = user.repositories.page_info.end_cursor;
    };

    let total = sizes.values().sum::<u64>().max(1) as f64;
    let mut languages: Vec<_> = sizes.into_iter().map(|(name, size)| (name, size as f64 / total)).collect();
    languages.sort_by(|a, b| b.1.total_cmp(&a.1));
    Ok(Profile { avatar: fetch_avatar(&avatar_url)?, languages })
}
