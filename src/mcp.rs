//! Replies are short plain text to save agents' tokens.

use std::collections::HashSet;
use std::fmt::Write;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;

use anyhow::Result;
use axum::http::request::Parts;
use rmcp::handler::server::router::tool::ToolRouter;
use rmcp::handler::server::tool::ToolCallContext;
use rmcp::handler::server::wrapper::Parameters;
use rmcp::model::{
    CallToolRequestParams, CallToolResponse, CallToolResult, ClientConfig, ContentBlock, Extensions, Implementation,
    ServerCapabilities, ServerConfig,
};
use rmcp::service::RequestContext;
use rmcp::transport::streamable_http_server::session::local::LocalSessionManager;
use rmcp::transport::streamable_http_server::{StreamableHttpServerConfig, StreamableHttpService};
use rmcp::{ErrorData, RoleServer, ServerHandler, tool, tool_handler, tool_router};
use schemars::JsonSchema;
use serde::Deserialize;
use tokio_util::sync::CancellationToken;

use crate::home::Home;
use crate::share::{self, Net};
use crate::store::{self, Error, Project, Store, Task, TaskPatch, short_time};

/// An old board has thousands of done tasks, and closed ones pile up the same way.
const DONE_LISTED: usize = 20;

macro_rules! instructions {
    ($whose:literal, $project:literal) => {
        concat!(
            "The user's kanban board, on ",
            $whose,
            " machine, for all their projects. Tasks look like api#12. ",
            $project,
            " Keep it current unasked: doing when you start a task, comments on what you did, review when you \
             finish or get stuck, url for a PR you opened. Move to review with update_task's comment saying how \
             to resume this session, and escalated if you need the user. Leave done and human tasks to the user. \
             Link files as [name](file:///path)."
        )
    };
}

const INSTRUCTIONS: &str =
    instructions!("this", "Without `project`, Kanzo uses the project linked to this folder's git repo.");
const HTTP_INSTRUCTIONS: &str =
    instructions!("their", "Over HTTP Kanzo can't see your folder, so pass `project` (see list_projects).");

const NO_PROJECTS: &str = "There are no projects yet. Create one with create_project.";

pub async fn serve(home: Home) -> Result<()> {
    let ctx = Ctx::at(home, std::env::current_dir().unwrap_or_default());
    let server = Kanzo { ctx: Arc::new(ctx), tool_router: Kanzo::tools() };
    serve_stdio(server).await
}

/// `kanzo add`: a create_task call from the terminal, with the reply an agent gets.
pub async fn add(home: Home, args: CreateTaskArgs) -> Result<String, String> {
    add_at(home, std::env::current_dir().unwrap_or_default(), args).await
}

async fn add_at(home: Home, folder: PathBuf, args: CreateTaskArgs) -> Result<String, String> {
    let ctx = Ctx::at(home, folder.clone());
    // As for an agent's call: a computer that joined a shared board adds the task there.
    if let Net::Joined(host) = Net::load(&ctx.home) {
        let client = ClientConfig::new(Default::default(), Implementation::new("kanzo", env!("CARGO_PKG_VERSION")));
        let CreateTaskArgs { title, description, images, project, tags, status, human, priority, waits_on } = args;
        let texts = [
            ("title", Some(title)),
            ("description", description),
            ("images", images),
            ("project", project),
            ("tags", tags),
            ("status", status),
            ("priority", priority),
            ("waits_on", waits_on),
        ];
        // Only what was passed, as an agent sends it.
        let mut args: serde_json::Map<_, _> =
            texts.into_iter().filter_map(|(name, text)| Some((name.to_string(), text?.into()))).collect();
        if let Some(human) = human {
            args.insert("human".into(), human.into());
        }
        let mut upstream =
            share::Upstream::new(host, &folder, &ctx.repos, &ctx.images, ctx.home.config.image_limit_bytes());
        return upstream.call(client, "create_task", Some(args)).await;
    }
    let store = ctx.home.store().map_err(|e| e.to_string())?;
    create_task(&ctx, &store, args).map_err(|e| e.to_string())
}

#[cfg(unix)]
use crate::stdio::serve as serve_stdio;

/// Windows can't replace a running program, so there an agent's `kanzo mcp` keeps its version.
#[cfg(not(unix))]
async fn serve_stdio(server: Kanzo) -> Result<()> {
    use rmcp::ServiceExt;
    let service = server.serve(rmcp::transport::stdio()).await?;
    service.waiting().await?;
    Ok(())
}

/// `web::protect` checks Host and Origin, including when the board listens on the network,
/// so rmcp's localhost-only list is turned off.
pub fn http_service(home: Home, shutdown: CancellationToken) -> StreamableHttpService<Kanzo, LocalSessionManager> {
    let images = home.images();
    let ctx =
        Arc::new(Ctx { home, cwd: None, repos: Vec::new(), remotes: Vec::new(), images, host: Default::default() });
    let config = StreamableHttpServerConfig::default().disable_allowed_hosts().with_cancellation_token(shutdown);
    // rmcp makes a server per session, and for some requests; the tool list is built once.
    let tool_router = Kanzo::tools();
    StreamableHttpService::new(
        move || Ok(Kanzo { ctx: ctx.clone(), tool_router: tool_router.clone() }),
        Default::default(),
        config,
    )
}

struct Ctx {
    home: Home,
    cwd: Option<PathBuf>,
    repos: Vec<String>,
    /// The git remote of each of `repos`, when this process saw the folder itself.
    remotes: Vec<String>,
    images: PathBuf,
    host: tokio::sync::Mutex<Option<share::Upstream>>,
}

impl Ctx {
    /// For a process that sees the folder itself, like `kanzo mcp`.
    fn at(home: Home, cwd: PathBuf) -> Self {
        let (repos, remotes) = git_repos(&cwd);
        let images = home.images();
        Self { home, cwd: Some(cwd), repos, remotes, images, host: Default::default() }
    }

    fn scope(&self, store: &Store, name: Option<&str>) -> store::Result<Option<Project>> {
        if name.is_some_and(|p| p.trim().eq_ignore_ascii_case("all")) {
            return Ok(None);
        }
        self.project(store, name).map(Some)
    }

    fn project(&self, store: &Store, name: Option<&str>) -> store::Result<Project> {
        if let Some(name) = name.map(str::trim).filter(|n| !n.is_empty()) {
            return store.find_project(name);
        }
        for repo in &self.repos {
            if let Some(p) = store.project_by_repo(repo)? {
                return Ok(p);
            }
        }
        let all = store.list_projects()?;
        let known: Vec<_> = all.iter().filter(|p| !p.out_of_sight()).map(|p| p.slug.as_str()).collect();
        // No project is linked to this repo, or it would be found above, even archived.
        if known.is_empty() && !all.is_empty() {
            // A new project gets this repo, so the next call finds it.
            let create = match self.repos.first() {
                Some(repo) => format!("create one with create_project and repo \"{repo}\""),
                None => "create one with create_project".to_string(),
            };
            return Err(Error::NotFound(format!(
                "Cannot tell the project: {}. Pass `project` with the slug of one you know, or {create}.",
                store::ALL_ARCHIVED
            )));
        }
        let known = known.join(", ");
        let msg = match (self.cwd.as_ref().map(|c| c.display()), self.repos.first(), known.is_empty()) {
            (_, None, true) => NO_PROJECTS.to_string(),
            (None, ..) => {
                format!("Pass `project` (one of: {known}); over HTTP Kanzo cannot see which folder you work in.")
            }
            (Some(cwd), Some(repo), false) => format!(
                "No project is linked to {repo} (the git remote of {cwd}). Pass `project` (one of: {known}), \
                 link this repo to one with link_repo, or create a project for it with create_project and repo \"{repo}\"."
            ),
            (Some(cwd), Some(repo), true) => format!(
                "No project is linked to {repo} (the git remote of {cwd}), and there are no projects yet. \
                 Create one with create_project and repo \"{repo}\"."
            ),
            (Some(cwd), None, false) => {
                format!("Cannot tell the project: {cwd} has no git remote. Pass `project` (one of: {known}).")
            }
        };
        Err(Error::NotFound(msg))
    }

    /// The folder's remote for an owner/repo, so a repo linked by name keeps its host, like gitlab.com.
    fn remote(&self, repo: &str) -> String {
        let key = store::repo_from_url(repo);
        let at = self.repos.iter().position(|r| Some(r) == key.as_ref());
        match at.and_then(|i| self.remotes.get(i)) {
            Some(url) if store::origin_from_url(repo).is_none() => url.clone(),
            _ => repo.to_string(),
        }
    }
}

fn reply(outcome: Result<String, String>) -> CallToolResult {
    match outcome {
        Ok(text) => CallToolResult::success(vec![ContentBlock::text(text)]),
        Err(text) => CallToolResult::error(vec![ContentBlock::text(text)]),
    }
}

/// Clients on protocol 2026-07-28 name themselves on every request; older ones did once, in `initialize`.
fn caller(context: &RequestContext<RoleServer>) -> Option<Implementation> {
    match context.meta.protocol_version() {
        Some(_) => context.meta.client_info(),
        None => context.peer.peer_info().map(|p| p.client_info.clone()),
    }
}

/// What a comment from this client is signed with, when it has named itself.
fn client_name(context: &RequestContext<RoleServer>) -> Option<String> {
    caller(context).map(|i| i.name).filter(|n| !n.is_empty())
}

/// The folder's repos, and the remote each came from.
fn git_repos(dir: &std::path::Path) -> (Vec<String>, Vec<String>) {
    let Ok(text) = crate::home::output(Command::new("git").arg("-C").arg(dir).args(["remote", "-v"])) else {
        return Default::default();
    };
    // `origin` first, so it wins when several remotes are linked to different projects.
    let mut lines: Vec<&str> = text.lines().collect();
    lines.sort_by_key(|l| !l.starts_with("origin\t"));
    let (mut repos, mut remotes) = (Vec::new(), Vec::new());
    for line in lines {
        if let Some(url) = line.split_whitespace().nth(1)
            && let Some(repo) = store::repo_from_url(url)
            && !repos.contains(&repo)
        {
            repos.push(repo);
            remotes.push(url.to_string());
        }
    }
    (repos, remotes)
}

#[derive(Clone)]
pub struct Kanzo {
    ctx: Arc<Ctx>,
    tool_router: ToolRouter<Self>,
}

/// Agents are told it is a string, which keeps the tool schemas short; a bare number is accepted too.
#[derive(Deserialize)]
#[serde(untagged)]
enum TaskKey {
    Number(i64),
    Text(String),
}

impl TaskKey {
    fn find(&self, store: &Store) -> store::Result<Task> {
        match self {
            TaskKey::Number(n) => store.get_task(*n),
            TaskKey::Text(s) => store.find_task(s),
        }
    }
}

#[derive(Deserialize, JsonSchema)]
struct CreateProjectArgs {
    /// Short lowercase id, like api.
    slug: String,
    name: Option<String>,
    /// owner/repo.
    repo: Option<String>,
}

#[derive(Deserialize, JsonSchema)]
struct ListTasksArgs {
    /// Slug, or "all".
    project: Option<String>,
    /// One column, or "all". Done is left out by default.
    status: Option<String>,
    /// Words, or tag: status: project: title: description: url: comment: id: comments: images: created: updated:
    /// priority: is:human is:waiting has: no:, like tag:bug -status:done. Includes done.
    filter: Option<String>,
}

#[derive(Deserialize, JsonSchema)]
struct TaskArgs {
    /// Like api#12.
    #[schemars(with = "String")]
    id: TaskKey,
}

#[derive(Deserialize, JsonSchema)]
pub struct CreateTaskArgs {
    pub title: String,
    /// Markdown.
    pub description: Option<String>,
    /// Comma-separated paths of PNG, JPEG, GIF or WebP images to attach.
    pub images: Option<String>,
    /// Slug.
    pub project: Option<String>,
    /// Comma-separated.
    pub tags: Option<String>,
    /// Column; defaults to todo.
    pub status: Option<String>,
    /// For the user, not for agents.
    pub human: Option<bool>,
    /// P0 (highest) to P3.
    pub priority: Option<String>,
    /// Tasks it waits on, like api#12.
    pub waits_on: Option<String>,
}

#[derive(Deserialize, JsonSchema)]
struct UpdateTaskArgs {
    /// Like api#12.
    #[schemars(with = "String")]
    id: TaskKey,
    title: Option<String>,
    /// Markdown.
    description: Option<String>,
    /// Comma-separated paths of PNG, JPEG, GIF or WebP images to attach.
    images: Option<String>,
    /// Column, like review.
    status: Option<String>,
    /// Slug to move it to.
    project: Option<String>,
    /// Comma-separated; "" clears.
    tags: Option<String>,
    /// For the user, not for agents.
    human: Option<bool>,
    /// P0 (highest) to P3; "" clears.
    priority: Option<String>,
    /// A link; "" clears.
    url: Option<String>,
    /// Tasks it waits on, like api#12; "" clears.
    waits_on: Option<String>,
    /// Saved with the change, or not at all; up to 16 KiB. To hand off: Completed, Remaining, Verified, Next step.
    comment: Option<String>,
    /// Asks the user to look; the task's next move clears it.
    escalated: Option<bool>,
}

#[derive(Deserialize, JsonSchema)]
struct AddCommentArgs {
    /// Like api#12.
    #[schemars(with = "String")]
    id: TaskKey,
    /// Markdown.
    body: String,
    /// Comma-separated paths of PNG, JPEG, GIF or WebP images to attach.
    images: Option<String>,
    /// Defaults to your client's name.
    author: Option<String>,
}

#[derive(Deserialize, JsonSchema)]
struct LinkRepoArgs {
    /// Slug.
    project: String,
    /// owner/repo.
    repo: String,
}

#[derive(Deserialize, JsonSchema)]
struct NextTaskArgs {
    /// Slug, or "all".
    project: Option<String>,
    /// As in list_tasks, like tag:bug.
    filter: Option<String>,
}

impl Kanzo {
    /// Drops rmcp's `$schema` line and the `null` of optional fields: agents read this list in
    /// every session, so each byte counts.
    fn tools() -> ToolRouter<Self> {
        let mut router = Self::tool_router();
        for route in router.map.values_mut() {
            let mut schema = (*route.attr.input_schema).clone();
            schema.remove("$schema");
            // Optional fields are typed `["string", "null"]`; leaving them out of
            // `required` already says they're optional.
            if let Some(serde_json::Value::Object(props)) = schema.get_mut("properties") {
                for prop in props.values_mut() {
                    if let Some(kind) = prop.get_mut("type")
                        && let Some(first) = kind.as_array().and_then(|k| k.first()).cloned()
                    {
                        *kind = first;
                    }
                }
            }
            route.attr.input_schema = Arc::new(schema);
        }
        router
    }
}

#[tool_router]
impl Kanzo {
    async fn run(&self, f: impl FnOnce(&Ctx, &Store) -> store::Result<String> + Send + 'static) -> CallToolResult {
        self.run_for(&Extensions::default(), f).await
    }

    async fn run_for(
        &self,
        ext: &Extensions,
        f: impl FnOnce(&Ctx, &Store) -> store::Result<String> + Send + 'static,
    ) -> CallToolResult {
        let header = |name| {
            let value = ext.get::<Parts>()?.headers.get(name)?;
            Some(String::from_utf8_lossy(value.as_bytes()).into_owned())
        };
        let ctx = match header(share::FOLDER_HEADER) {
            Some(folder) => Arc::new(Ctx {
                home: self.ctx.home.clone(),
                cwd: Some(folder.into()),
                repos: header(share::REPOS_HEADER)
                    .unwrap_or_default()
                    .split(',')
                    .filter(|r| !r.is_empty())
                    .map(String::from)
                    .collect(),
                remotes: Vec::new(),
                images: header(share::IMAGES_HEADER).map_or_else(|| self.ctx.images.clone(), PathBuf::from),
                host: Default::default(),
            }),
            None => self.ctx.clone(),
        };
        let outcome = tokio::task::spawn_blocking(move || {
            let store = ctx.home.store().map_err(|e| e.to_string())?;
            f(&ctx, &store).map_err(|e| e.to_string())
        })
        .await
        .unwrap_or_else(|e| Err(format!("internal error: {e}")));
        reply(outcome)
    }

    #[tool(description = "List projects with their repos and open task counts.")]
    async fn list_projects(&self, ext: Extensions) -> Result<CallToolResult, ErrorData> {
        Ok(self
            .run_for(&ext, |ctx, store| {
                let projects = store.list_projects()?;
                if projects.is_empty() {
                    return Ok(NO_PROJECTS.into());
                }
                // Over all projects, so an archived one that this repo is linked to is not skipped
                // for another that is: the row is marked only if that project is shown.
                let here = projects.iter().find(|p| p.repos.iter().any(|r| ctx.repos.contains(r)));
                // Archived projects with no open task are for the user; their slug still works.
                let (archived, shown): (Vec<_>, Vec<_>) = projects.iter().partition(|p| p.out_of_sight());
                let mut out = String::new();
                for p in &shown {
                    out.push_str(&p.slug);
                    if p.name != p.slug {
                        let _ = write!(out, " \"{}\"", p.name);
                    }
                    if !p.repos.is_empty() {
                        let _ = write!(out, " ({})", p.repos.join(", "));
                    }
                    let _ = write!(out, ": {} open of {}", p.open, p.total);
                    if here.is_some_and(|h| h.id == p.id) {
                        out.push_str(" <- current repo");
                    }
                    out.push('\n');
                }
                if !archived.is_empty() {
                    let _ = writeln!(out, "(+{} archived)", archived.len());
                }
                out.pop();
                Ok(out)
            })
            .await)
    }

    #[tool(description = "Create a project.")]
    async fn create_project(
        &self,
        Parameters(args): Parameters<CreateProjectArgs>,
    ) -> Result<CallToolResult, ErrorData> {
        Ok(self
            .run(move |ctx, store| {
                let repo = args.repo.map(|r| ctx.remote(&r));
                let p = store.create_project(&args.slug, args.name.as_deref().unwrap_or(""), repo.as_deref())?;
                let repo = p.repos.first().map(|r| format!(", linked to {r}")).unwrap_or_default();
                Ok(format!("Created project {} ({}){repo}.", p.slug, p.name))
            })
            .await)
    }

    #[tool(description = "Link another repo to a project.")]
    async fn link_repo(&self, Parameters(args): Parameters<LinkRepoArgs>) -> Result<CallToolResult, ErrorData> {
        Ok(self
            .run(move |ctx, store| {
                let p = store.link_repo(&args.project, &ctx.remote(&args.repo))?;
                Ok(format!("Project {} is linked to {}.", p.slug, p.repos.join(", ")))
            })
            .await)
    }

    #[tool(description = "List tasks in board order.")]
    async fn list_tasks(
        &self,
        Parameters(args): Parameters<ListTasksArgs>,
        ext: Extensions,
    ) -> Result<CallToolResult, ErrorData> {
        Ok(self
            .run_for(&ext, move |ctx, store| {
                let project = ctx.scope(store, args.project.as_deref())?;
                let status = args.status.map(|s| s.trim().to_ascii_lowercase()).filter(|s| !s.is_empty());
                let only = match status.as_deref() {
                    Some("all") | None => None,
                    Some(s) => {
                        store.check_status(s)?;
                        Some(s)
                    }
                };
                let filter = args.filter.filter(|f| !f.trim().is_empty());
                let keep = match (&filter, &status) {
                    (Some(_), _) => None,
                    (None, None) => Some(0),
                    (None, Some(_)) => Some(DONE_LISTED),
                };
                let (mut tasks, hidden) = store.list_tasks_keeping_done(project.as_ref().map(|p| p.id), only, keep)?;
                if let Some(filter) = &filter {
                    let found: HashSet<i64> = store.search_for_agent(filter)?.into_iter().map(|t| t.id).collect();
                    tasks.retain(|t| found.contains(&t.id));
                }
                let properties = store.hidden_properties()?;
                let mut out = String::new();
                let mut people = 0;
                for t in &tasks {
                    if t.human {
                        people += 1;
                    } else {
                        task_line(&mut out, t, &properties);
                        out.push('\n');
                    }
                }
                if out.is_empty() {
                    let scope = project.as_ref().map_or("any project", |p| p.slug.as_str());
                    let _ = writeln!(out, "No tasks in {scope}.");
                }
                if people > 0 && shown(&properties, "human") {
                    let _ = writeln!(
                        out,
                        "({people} human {} not shown: for the user, not for agents)",
                        store::tasks(people)
                    );
                }
                for (hidden, done) in hidden.into_iter().zip(store::FINISHED) {
                    if hidden > 0 && status.is_none() {
                        let _ = writeln!(out, "({hidden} {done} not shown; pass status \"{done}\" or \"all\")");
                    } else if hidden > 0 {
                        let _ = writeln!(out, "({hidden} older {done} not shown)");
                    }
                }
                out.pop();
                Ok(out)
            })
            .await)
    }

    #[tool(description = "Show a task with its comments and image paths.")]
    async fn get_task(
        &self,
        Parameters(args): Parameters<TaskArgs>,
        ext: Extensions,
    ) -> Result<CallToolResult, ErrorData> {
        Ok(self
            .run_for(&ext, move |ctx, store| {
                let task = args.id.find(store)?;
                task_detail(ctx, store, &task)
            })
            .await)
    }

    #[tool(description = "Add a task, to todo unless you pass status.")]
    async fn create_task(
        &self,
        Parameters(args): Parameters<CreateTaskArgs>,
        ext: Extensions,
    ) -> Result<CallToolResult, ErrorData> {
        Ok(self.run_for(&ext, move |ctx, store| create_task(ctx, store, args)).await)
    }

    #[tool(description = "Change the fields you pass.")]
    async fn update_task(
        &self,
        Parameters(args): Parameters<UpdateTaskArgs>,
        context: RequestContext<RoleServer>,
    ) -> Result<CallToolResult, ErrorData> {
        let client = client_name(&context);
        let author = client.clone().unwrap_or_else(|| "agent".into());
        Ok(self
            .run(move |ctx, store| {
                let before = args.id.find(store)?;
                let images = save_images(&ctx.home, store, args.images)?;
                let status = args.status.map(|s| s.trim().to_ascii_lowercase());
                // Moving a task into doing takes it.
                let taken_by = client.filter(|_| status.as_deref() == Some("doing") && before.status != "doing");
                let project = args.project.as_deref().map(str::trim).filter(|p| !p.is_empty());
                let project_id = project.map(|p| store.find_project(p)).transpose()?.map(|p| p.id);
                // A comment that is present but empty or too long is refused, with the rest of the update.
                let comment = args.comment.as_deref().map(|body| store::NewComment { author: &author, body });
                let noted = comment.is_some();
                let after = store.update_task_with_comment(
                    before.id,
                    TaskPatch {
                        title: args.title,
                        description: args.description,
                        status,
                        tags: args.tags,
                        project_id,
                        human: args.human,
                        priority: args.priority,
                        url: args.url,
                        waits_on: args.waits_on,
                        escalated: args.escalated,
                        taken_by,
                    },
                    comment,
                )?;
                for file in &images {
                    store.add_image(after.id, file)?;
                }
                let was = if before.project != after.project { format!("{} -> ", before.key()) } else { String::new() };
                let moved = if before.status != after.status {
                    format!(", {} -> {}", before.status, after.status)
                } else {
                    String::new()
                };
                let mut out =
                    format!("Updated {was}{}{moved}: {}{}", after.key(), after.title, waits_note(store, &after)?);
                if noted {
                    let _ = write!(out, "\nComment added as {author}.");
                }
                Ok(out)
            })
            .await)
    }

    #[tool(description = "Comment on a task, like to report progress.")]
    async fn add_comment(
        &self,
        Parameters(args): Parameters<AddCommentArgs>,
        context: RequestContext<RoleServer>,
    ) -> Result<CallToolResult, ErrorData> {
        let client = client_name(&context);
        let author = args.author.filter(|a| !a.trim().is_empty()).or(client).unwrap_or_else(|| "agent".into());
        Ok(self
            .run(move |ctx, store| {
                let task = args.id.find(store)?;
                let images = save_images(&ctx.home, store, args.images)?;
                store.add_comment(task.id, &author, &args.body, &images)?;
                Ok(format!("Comment added to {} as {author}.", task.key()))
            })
            .await)
    }

    #[tool(description = "Take the top todo task, P0 first, move it to doing and show it.")]
    async fn next_task(
        &self,
        Parameters(args): Parameters<NextTaskArgs>,
        context: RequestContext<RoleServer>,
    ) -> Result<CallToolResult, ErrorData> {
        let taken_by = client_name(&context);
        Ok(self
            .run_for(&context.extensions, move |ctx, store| {
                let project = ctx.scope(store, args.project.as_deref())?;
                let id = project.as_ref().map(|p| p.id);
                let filter = args.filter.as_deref().unwrap_or("");
                match store.next_task_matching(id, filter, taken_by.as_deref())? {
                    Some(task) => Ok(format!("Moved to {}:\n{}", task.status, task_detail(ctx, store, &task)?)),
                    None => {
                        let waiting = store.waiting_in_todo(id, filter)?;
                        let scope = project.map_or("any project".into(), |p| p.slug);
                        Ok(match waiting {
                            0 => format!("Nothing in todo for {scope}."),
                            1 => format!("Nothing ready in todo for {scope}: 1 task waits on others."),
                            n => format!("Nothing ready in todo for {scope}: {n} tasks wait on others."),
                        })
                    }
                }
            })
            .await)
    }

    #[tool(description = "Delete a task with its comments and images. Can't be undone.")]
    async fn delete_task(&self, Parameters(args): Parameters<TaskArgs>) -> Result<CallToolResult, ErrorData> {
        Ok(self
            .run(move |ctx, store| {
                let task = args.id.find(store)?;
                let properties = store.hidden_properties()?;
                ctx.home.deleting_images(store, store::ImagesOf::Task(task.id), || store.delete_task(task.id))?;
                let count = if shown(&properties, "comments") { task.comments } else { 0 };
                let comments = match count {
                    0 => String::new(),
                    1 => " and its comment".into(),
                    n => format!(" and its {n} comments"),
                };
                Ok(format!("Deleted {}{comments}: {}", task.key(), task.title))
            })
            .await)
    }
}

// Serve the router built once in `tools()`; by default the macro builds a new,
// untrimmed one for every request.
#[tool_handler(router = self.tool_router)]
impl ServerHandler for Kanzo {
    /// Checked on every call, so agents already running switch boards when this computer joins or leaves.
    async fn call_tool(
        &self,
        request: CallToolRequestParams,
        context: RequestContext<RoleServer>,
    ) -> Result<CallToolResponse, ErrorData> {
        // Over HTTP, the board itself sends calls on when it joined another.
        if let Some(cwd) = &self.ctx.cwd
            && let Net::Joined(host) = Net::load(&self.ctx.home)
        {
            let mut upstream = self.ctx.host.lock().await;
            if upstream.as_ref().is_none_or(|u| u.host() != host) {
                *upstream = Some(share::Upstream::new(
                    host,
                    cwd,
                    &self.ctx.repos,
                    &self.ctx.images,
                    self.ctx.home.config.image_limit_bytes(),
                ));
            }
            let client = share::handshake(context.peer.peer_info().as_deref(), &context.meta);
            let upstream = upstream.as_mut().expect("set above");
            let outcome = upstream.call(client, &request.name, request.arguments).await;
            return Ok(reply(outcome).into());
        }
        self.tool_router.call(ToolCallContext::new(self, request, context)).await
    }

    fn get_info(&self) -> ServerConfig {
        ServerConfig::new(ServerCapabilities::builder().enable_tools().enable_tool_list_changed().build())
            .with_server_info(Implementation::new("kanzo", env!("CARGO_PKG_VERSION")))
            .with_instructions(if self.ctx.cwd.is_some() { INSTRUCTIONS } else { HTTP_INSTRUCTIONS })
    }
}

/// What the create_task tool does, for `kanzo add` too.
fn create_task(ctx: &Ctx, store: &Store, args: CreateTaskArgs) -> store::Result<String> {
    let CreateTaskArgs { title, description, images, project, tags, status, human, priority, waits_on } = args;
    let project = ctx.project(store, project.as_deref())?;
    let images = save_images(&ctx.home, store, images)?;
    let status = status.map(|s| s.trim().to_ascii_lowercase()).filter(|s| !s.is_empty());
    let patch = TaskPatch { description, status, tags, human, priority, waits_on, ..Default::default() };
    let t = store.create_task_in(project.id, &title, patch)?;
    for file in &images {
        store.add_image(t.id, file)?;
    }
    Ok(format!("Created {} in {}: {}{}", t.key(), t.status, t.title, waits_note(store, &t)?))
}

/// Copies the images an agent names by path into Kanzo's images folder, and returns the names it
/// saved. A name Kanzo already saved is taken as is: a joined board's client uploads the file
/// before it sends the call.
fn save_images(home: &Home, db: &Store, images: Option<String>) -> store::Result<Vec<String>> {
    let Some(images) = images else { return Ok(Vec::new()) };
    let mut files = Vec::new();
    for named in images.split(',').map(str::trim).filter(|p| !p.is_empty()) {
        let path = crate::home::image_path(named);
        if store::valid_image_file(path) {
            // A name already saved counts too, staged as a file or already in the database.
            if crate::home::is_file(&home.images().join(path)) || db.image_blob(path)?.is_some() {
                files.push(path.to_string());
                continue;
            }
            return Err(Error::Invalid(format!("no saved image {path:?}")));
        }
        let bytes = crate::home::read_image(Path::new(path), home.config.image_limit_bytes())
            .map_err(|e| Error::Invalid(format!("cannot read the image {path:?}: {e}")))?;
        if bytes.len() > home.config.image_limit_bytes() {
            return Err(Error::Invalid(format!("the image {path:?} is over {} MiB", home.config.image_limit)));
        }
        let Some(ext) = store::image_ext(&bytes) else {
            return Err(Error::Invalid(format!("{path:?} is not a PNG, JPEG, GIF or WebP image")));
        };
        let saved =
            home.save_image(&bytes, ext).map_err(|e| Error::Invalid(format!("cannot save the image {path:?}: {e}")))?;
        files.push(saved.file_name().unwrap_or_default().to_string_lossy().into_owned());
    }
    Ok(files)
}

fn shown(hidden: &[String], property: &str) -> bool {
    !hidden.iter().any(|p| p == property)
}

fn task_line(out: &mut String, t: &Task, hidden: &[String]) {
    match &t.taken_by {
        Some(by) => {
            let _ = write!(out, "{} [{} by {by}] ", t.key(), t.status);
        }
        None => {
            let _ = write!(out, "{} [{}] ", t.key(), t.status);
        }
    }
    if let Some(p) = t.priority.filter(|_| shown(hidden, "priority")) {
        let _ = write!(out, "P{p} ");
    }
    out.push_str(&t.title);
    if shown(hidden, "tags") {
        write_tags(out, t);
    }
    if shown(hidden, "waiting") {
        write_waits(out, t);
    }
    match if shown(hidden, "comments") { t.comments } else { 0 } {
        0 => {}
        1 => out.push_str(" (1 comment)"),
        n => {
            let _ = write!(out, " ({n} comments)");
        }
    }
}

fn write_tags(out: &mut String, t: &Task) {
    if !t.tags.is_empty() {
        let _ = write!(out, " {{{}}}", t.tags.join(", "));
    }
}

fn write_waits(out: &mut String, t: &Task) {
    if !t.waiting_on.is_empty() {
        let ids: Vec<String> = t.waiting_on.iter().map(|id| format!("#{id}")).collect();
        let _ = write!(out, " (waits on {})", ids.join(", "));
    }
}

/// Tells an agent that moved or changed a task that it's still waiting; moving one anyway is allowed.
fn waits_note(store: &Store, t: &Task) -> store::Result<String> {
    let mut note = String::new();
    if !t.waiting_on.is_empty() && shown(&store.hidden_properties()?, "waiting") {
        write_waits(&mut note, t);
    }
    Ok(note)
}

fn task_detail(ctx: &Ctx, store: &Store, t: &Task) -> store::Result<String> {
    let hidden = store.hidden_properties()?;
    let comments = if shown(&hidden, "comments") { store.list_comments(t.id)? } else { Vec::new() };
    let images = if shown(&hidden, "images") { store.list_images(t.id)? } else { Vec::new() };
    let dir = &ctx.images;
    // In blob mode there is no file path to name; the name is the reference.
    let blob = ctx.home.config.blob_images();
    let paths = |comment: Option<i64>| -> Vec<String> {
        images
            .iter()
            .filter(|i| i.comment_id == comment)
            .map(|i| if blob { i.file.clone() } else { dir.join(&i.file).display().to_string() })
            .collect()
    };
    let (created, updated) = (short_time(&t.created_at), short_time(&t.updated_at));
    let mut out = format!("{} {}", t.key(), t.title);
    if shown(&hidden, "tags") {
        write_tags(&mut out, t);
    }
    let _ = write!(out, "\nstatus: {}", t.status);
    if let Some(by) = &t.taken_by {
        let _ = write!(out, ", taken by {by}");
    }
    // Right after the status, which it qualifies.
    if shown(&hidden, "waiting") {
        write_waits(&mut out, t);
    }
    if let Some(p) = t.priority.filter(|_| shown(&hidden, "priority")) {
        let _ = write!(out, ", priority: P{p}");
    }
    if t.human && shown(&hidden, "human") {
        out.push_str(", human: for the user, not for agents");
    }
    if t.escalated {
        out.push_str(", escalated to the user");
    }
    if shown(&hidden, "created") {
        let _ = write!(out, ", created {created}");
    }
    if updated != created && shown(&hidden, "updated") {
        let _ = write!(out, ", updated {updated}");
    }
    if !t.url.is_empty() && shown(&hidden, "url") {
        let _ = write!(out, "\nurl: {}", t.url);
    }
    out.push('\n');
    if !t.description.is_empty() && shown(&hidden, "description") {
        let _ = writeln!(out, "\n{}", t.description);
    }
    let own = paths(None);
    if !own.is_empty() {
        let _ = writeln!(out, "\nImages: {}", own.join(", "));
    }
    if !comments.is_empty() {
        let _ = writeln!(out, "\nComments ({}):", comments.len());
        for c in &comments {
            let _ = write!(out, "- {}, {}: {}", c.author, short_time(&c.created_at), c.body);
            let attached = paths(Some(c.id));
            if !attached.is_empty() {
                let sep = if c.body.is_empty() { "" } else { " " };
                let _ = write!(out, "{sep}[images: {}]", attached.join(", "));
            }
            out.push('\n');
        }
    }
    out.truncate(out.trim_end().len());
    Ok(out)
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};
    use tokio::io::{
        AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader, DuplexStream, Lines, ReadHalf, WriteHalf,
    };

    use rmcp::ServiceExt;

    use super::*;

    const STATELESS: &str = "2026-07-28";

    /// The client side of a `kanzo mcp` on stdio.
    struct Agent {
        lines: Lines<BufReader<ReadHalf<DuplexStream>>>,
        write: WriteHalf<DuplexStream>,
    }

    impl Agent {
        fn start(home: Home, folder: &std::path::Path) -> Self {
            let server = Kanzo { ctx: Arc::new(Ctx::at(home, folder.into())), tool_router: Kanzo::tools() };
            let (ours, theirs) = tokio::io::duplex(1 << 16);
            tokio::spawn(async move { server.serve(tokio::io::split(theirs)).await.unwrap().waiting().await });
            let (read, write) = tokio::io::split(ours);
            Self { lines: BufReader::new(read).lines(), write }
        }

        /// The reply to `message`, or `None` for a notification.
        async fn send(&mut self, message: Value) -> Option<Value> {
            self.write.write_all(format!("{message}\n").as_bytes()).await.unwrap();
            let id = message.get("id")?;
            loop {
                let reply: Value = serde_json::from_str(&self.lines.next_line().await.unwrap().unwrap()).unwrap();
                if &reply["id"] == id {
                    return Some(reply);
                }
            }
        }
    }

    fn block_on<F: std::future::Future>(f: F) -> F::Output {
        tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap().block_on(f)
    }

    fn board() -> (tempfile::TempDir, Home, Task) {
        let dir = tempfile::tempdir().unwrap();
        let home = Home::open(dir.path().to_path_buf()).unwrap();
        let store = home.store().unwrap();
        let project = store.create_project("api", "", None).unwrap();
        let task = store.create_task(project.id, "Ship it", "").unwrap();
        (dir, home, task)
    }

    /// Serves `home`'s MCP over HTTP on a free port, as a shared board does.
    async fn shared(home: Home) -> u16 {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let app = axum::Router::new().nest_service("/mcp", http_service(home, CancellationToken::new()));
        tokio::spawn(async move { axum::serve(listener, app).await });
        port
    }

    fn authors(home: &Home, task: &Task) -> Vec<String> {
        home.store().unwrap().list_comments(task.id).unwrap().into_iter().map(|c| c.author).collect()
    }

    fn call_message(name: &str, args: Value, meta: Value) -> Value {
        json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/call",
                "params": { "name": name, "arguments": args, "_meta": meta } })
    }

    fn comment(task: &Task, meta: Value) -> Value {
        call_message("add_comment", json!({ "id": task.key(), "body": "done" }), meta)
    }

    fn text(reply: &Value) -> &str {
        reply["result"]["content"][0]["text"].as_str().unwrap()
    }

    const HANDOFF: &str = "Completed: the API\nRemaining: the tests\nVerified: cargo check\nNext step: run cargo test";

    /// A `tools/call` over HTTP as a client that never opened a session sends it; the raw reply.
    async fn post(port: u16, tool: &str, message: Value) -> String {
        let body = message.to_string();
        let mut conn = tokio::net::TcpStream::connect(("127.0.0.1", port)).await.unwrap();
        let head = format!(
            "POST /mcp HTTP/1.0\r\nHost: 127.0.0.1\r\nContent-Type: application/json\r\n\
             Accept: application/json, text/event-stream\r\nMCP-Protocol-Version: {STATELESS}\r\n\
             Mcp-Method: tools/call\r\nMcp-Name: {tool}\r\nContent-Length: {}\r\n\r\n",
            body.len()
        );
        conn.write_all(format!("{head}{body}").as_bytes()).await.unwrap();
        let mut reply = String::new();
        conn.read_to_string(&mut reply).await.unwrap();
        reply
    }

    fn stateless(client: Option<&str>) -> Value {
        let mut meta = json!({
            "io.modelcontextprotocol/protocolVersion": STATELESS,
            "io.modelcontextprotocol/clientCapabilities": {},
        });
        if let Some(name) = client {
            meta["io.modelcontextprotocol/clientInfo"] = json!({ "name": name, "version": "1" });
        }
        meta
    }

    /// A folder whose git remote is `url`.
    fn checkout(url: &str) -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        for args in [&["init", "--quiet"][..], &["remote", "add", "origin", url]] {
            assert!(Command::new("git").arg("-C").arg(dir.path()).args(args).status().unwrap().success());
        }
        dir
    }

    /// The arguments as `kanzo add` passes them.
    fn parsed(args: Value) -> CreateTaskArgs {
        serde_json::from_value(args).unwrap()
    }

    #[test]
    fn kanzo_add_puts_a_task_in_the_project_of_the_folders_repo_and_replies_as_create_task_does() {
        block_on(async {
            let (_dir, home, _) = board();
            home.store().unwrap().link_repo("api", "acme/api").unwrap();
            let folder = checkout("git@github.com:acme/api.git");

            let args = json!({ "title": " Fix the login redirect ", "description": null, "human": null });
            let said = add_at(home.clone(), folder.path().into(), parsed(args)).await.unwrap();
            assert_eq!(said, "Created api#2 in todo: Fix the login redirect");

            let args = json!({ "title": "Fix it", "project": "api", "description": "details", "tags": "bug,ui",
                               "priority": "p1", "status": " Doing ", "waits_on": "api#2", "human": true });
            let mut agent = Agent::start(home.clone(), folder.path());
            let reply = agent.send(call_message("create_task", args.clone(), stateless(None))).await.unwrap();
            let said = add_at(home.clone(), folder.path().into(), parsed(args)).await.unwrap();
            assert_eq!(said, text(&reply).replace("api#3", "api#4"));
            assert!(said.starts_with("Created api#4 in doing: Fix it"), "{said}");
            let store = home.store().unwrap();
            let (theirs, ours) = (store.find_task("api#3").unwrap(), store.find_task("api#4").unwrap());
            assert_eq!((ours.description.as_str(), ours.human, &ours.priority), ("details", true, &Some(1)));
            assert_eq!((&ours.tags, &ours.priority, &ours.status), (&theirs.tags, &theirs.priority, &theirs.status));
        });
    }

    #[test]
    fn kanzo_add_refuses_what_create_task_refuses_in_the_same_words() {
        block_on(async {
            let (_dir, home, _) = board();
            let folder = checkout("git@github.com:acme/web.git");
            let mut agent = Agent::start(home.clone(), folder.path());
            for args in [
                json!({ "title": "Fix it" }),
                json!({ "title": "  ", "project": "api" }),
                json!({ "title": "Fix it", "project": "nope" }),
                json!({ "title": "Fix it", "project": "api", "status": "later" }),
                json!({ "title": "Fix it", "project": "api", "priority": "P9" }),
            ] {
                let reply = agent.send(call_message("create_task", args.clone(), stateless(None))).await.unwrap();
                assert_eq!(reply["result"]["isError"], true, "{reply}");
                let refused = add_at(home.clone(), folder.path().into(), parsed(args)).await.unwrap_err();
                assert_eq!(refused, text(&reply));
            }
            assert!(home.store().unwrap().find_task("api#2").is_err());
        });
    }

    #[test]
    fn agents_attach_images_by_path_to_a_task_and_to_a_comment() {
        block_on(async {
            let (dir, home, _) = board();
            let mut agent = Agent::start(home.clone(), dir.path());
            let mut call = async |name: &str, args: Value| -> Value {
                let params = json!({ "name": name, "arguments": args, "_meta": stateless(None) });
                let message = json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": params });
                agent.send(message).await.unwrap()
            };
            let png = dir.path().join("shot.png");
            std::fs::write(&png, b"\x89PNG\r\n\x1a\nscreenshot").unwrap();
            let shot = png.display().to_string();

            let reply =
                call("create_task", json!({ "title": "With a screenshot", "project": "api", "images": shot })).await;
            assert_eq!(text(&reply), "Created api#2 in todo: With a screenshot");
            let store = home.store().unwrap();
            let images = store.list_images(2).unwrap();
            assert_eq!(images.len(), 1);
            let file = images[0].file.clone();
            assert!(store::valid_image_file(&file), "{file}");
            assert_eq!(std::fs::read(home.images().join(&file)).unwrap(), b"\x89PNG\r\n\x1a\nscreenshot");

            let path = home.images().join(&file).display().to_string();
            let detail = call("get_task", json!({ "id": "api#2" })).await;
            assert!(text(&detail).contains(&format!("Images: {path}")), "{detail}");

            // The same image on a comment is stored once, under the same name; a `file://` link works too.
            let reply =
                call("add_comment", json!({ "id": "api#2", "body": "Here it is", "images": format!("file://{shot}") }))
                    .await;
            assert_eq!(text(&reply), "Comment added to api#2 as agent.");
            let comments = store.list_comments(2).unwrap();
            assert_eq!(store.image_files(store::ImagesOf::Comment(comments[0].id)).unwrap(), [file]);
            assert_eq!(store.list_images(2).unwrap().len(), 2);

            // update_task attaches to the task, next to its description.
            let jpg = dir.path().join("before.jpg");
            std::fs::write(&jpg, b"\xff\xd8\xffjpeg").unwrap();
            let args = json!({ "id": "api#2", "description": "Details", "images": jpg.display().to_string() });
            assert_eq!(text(&call("update_task", args).await), "Updated api#2: With a screenshot");
            let files: Vec<_> = store.list_images(2).unwrap().into_iter().map(|i| i.file).collect();
            assert_eq!(files.len(), 3);
            assert!(files.iter().any(|f| f.ends_with(".jpg")), "{files:?}");
            assert_eq!(store.get_task(2).unwrap().description, "Details");
        });
    }

    #[test]
    fn an_image_that_is_not_one_is_refused_before_the_task_or_comment_is_saved() {
        block_on(async {
            let (dir, home, task) = board();
            let mut agent = Agent::start(home.clone(), dir.path());
            let mut call = async |name: &str, args: Value| -> Value {
                let params = json!({ "name": name, "arguments": args, "_meta": stateless(None) });
                let message = json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": params });
                agent.send(message).await.unwrap()
            };
            let notes = dir.path().join("notes.txt");
            std::fs::write(&notes, "not an image").unwrap();
            let args = json!({ "title": "No", "project": "api", "images": notes.display().to_string() });
            let reply = call("create_task", args).await;
            assert_eq!(reply["result"]["isError"], true, "{reply}");
            assert!(text(&reply).contains("is not a PNG, JPEG, GIF or WebP image"), "{reply}");
            assert!(home.store().unwrap().find_task("api#2").is_err());

            let missing = dir.path().join("missing.png").display().to_string();
            let reply = call("add_comment", json!({ "id": task.key(), "body": "Look", "images": missing })).await;
            assert_eq!(reply["result"]["isError"], true, "{reply}");
            assert!(text(&reply).contains("cannot read the image"), "{reply}");
            assert!(home.store().unwrap().list_comments(task.id).unwrap().is_empty());

            // A path that looks like a saved image is still read and checked, not trusted.
            let lookalike = dir.path().join("0123456789abcdef.png");
            std::fs::write(&lookalike, "not an image").unwrap();
            let args = json!({ "id": task.key(), "body": "Look", "images": lookalike.display().to_string() });
            let reply = call("add_comment", args).await;
            assert_eq!(reply["result"]["isError"], true, "{reply}");
            assert!(text(&reply).contains("is not a PNG, JPEG, GIF or WebP image"), "{reply}");

            // A symlink in the images folder is not a saved image either.
            #[cfg(unix)]
            {
                std::fs::create_dir_all(home.images()).unwrap();
                let link = home.images().join("fedcba9876543210.png");
                std::os::unix::fs::symlink(dir.path().join("notes.txt"), &link).unwrap();
                let args = json!({ "id": task.key(), "body": "Look", "images": "fedcba9876543210.png" });
                let reply = call("add_comment", args).await;
                assert_eq!(reply["result"]["isError"], true, "{reply}");
                assert!(text(&reply).contains("no saved image"), "{reply}");
            }
        });
    }

    #[test]
    fn on_a_computer_that_joined_kanzo_add_puts_the_task_on_the_shared_board() {
        block_on(async {
            let (_host_dir, host, _) = board();
            host.store().unwrap().link_repo("api", "acme/api").unwrap();
            let port = shared(host.clone()).await;
            let guest_dir = tempfile::tempdir().unwrap();
            std::fs::write(guest_dir.path().join(share::FILE), format!("join 127.0.0.1:{port}\n")).unwrap();
            let guest = Home::open(guest_dir.path().to_path_buf()).unwrap();
            let folder = checkout("https://github.com/acme/api");

            let args = json!({ "title": "Fix the login redirect", "project": null, "human": null });
            let said = add_at(guest.clone(), folder.path().into(), parsed(args)).await.unwrap();
            assert_eq!(said, "Created api#2 in todo: Fix the login redirect");
            assert_eq!(host.store().unwrap().find_task("api#2").unwrap().title, "Fix the login redirect");
            assert!(guest.store().unwrap().list_projects().unwrap().is_empty());

            let refused =
                add_at(guest, folder.path().into(), parsed(json!({ "title": "Fix it", "status": "later" }))).await;
            assert!(refused.unwrap_err().contains("later"));
        });
    }

    #[test]
    fn agents_close_a_task_once_the_board_has_the_column() {
        block_on(async {
            let (dir, home, task) = board();
            let mut agent = Agent::start(home.clone(), dir.path());
            let mut call = async |name: &str, args: Value| -> String {
                let params = json!({ "name": name, "arguments": args, "_meta": stateless(None) });
                let message = json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": params });
                let reply = agent.send(message).await.unwrap();
                reply["result"]["content"][0]["text"].as_str().unwrap().to_string()
            };
            let close = json!({ "id": task.key(), "status": "closed" });
            let refused = call("update_task", close.clone()).await;
            assert!(refused.contains("use one of: todo, doing, review, done"), "{refused}");
            assert!(!refused.contains("closed,"), "{refused}");

            home.store().unwrap().set_column(store::CLOSED, true).unwrap();
            assert_eq!(call("update_task", close).await, "Updated api#1, todo -> closed: Ship it");
            let open = call("list_tasks", json!({ "project": "api" })).await;
            assert_eq!(open, "No tasks in api.\n(1 closed not shown; pass status \"closed\" or \"all\")");
            assert_eq!(
                call("list_tasks", json!({ "project": "api", "status": "closed" })).await,
                "api#1 [closed] Ship it"
            );
            assert_eq!(call("list_tasks", json!({ "project": "api", "status": "done" })).await, "No tasks in api.");
            assert_eq!(call("next_task", json!({ "project": "api" })).await, "Nothing in todo for api.");
        });
    }

    #[test]
    fn agents_see_what_a_task_waits_on_and_why_nothing_is_ready() {
        block_on(async {
            let (dir, home, blocker) = board();
            let mut agent = Agent::start(home.clone(), dir.path());
            let mut call = async |name: &str, args: Value| -> String {
                let params = json!({ "name": name, "arguments": args, "_meta": stateless(None) });
                let message = json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": params });
                let reply = agent.send(message).await.unwrap();
                reply["result"]["content"][0]["text"].as_str().unwrap().to_string()
            };
            let waiting =
                call("create_task", json!({ "title": "Then this", "project": "api", "waits_on": blocker.key() })).await;
            assert_eq!(waiting, "Created api#2 in todo: Then this (waits on #1)");
            assert!(call("list_tasks", json!({ "project": "api" })).await.contains("Then this (waits on #1)"));
            assert!(call("get_task", json!({ "id": "api#2" })).await.contains("status: todo (waits on #1)"));

            call("update_task", json!({ "id": "api#1", "status": "doing" })).await;
            let next = call("next_task", json!({ "project": "api" })).await;
            assert_eq!(next, "Nothing ready in todo for api: 1 task waits on others.");
            let moved = call("update_task", json!({ "id": "api#2", "status": "doing" })).await;
            assert_eq!(moved, "Updated api#2, todo -> doing: Then this (waits on #1)");
            let next = call("next_task", json!({ "project": "api" })).await;
            assert_eq!(next, "Nothing in todo for api.");

            home.store().unwrap().set_property("waiting", false).unwrap();
            assert!(!call("get_task", json!({ "id": "api#2" })).await.contains("waits on"));
        });
    }

    #[test]
    fn agents_move_a_task_to_another_project() {
        block_on(async {
            let (dir, home, task) = board();
            home.store().unwrap().create_project("web", "", None).unwrap();
            let mut agent = Agent::start(home.clone(), dir.path());
            let mut call = async |name: &str, args: Value| -> String {
                let params = json!({ "name": name, "arguments": args, "_meta": stateless(None) });
                let message = json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": params });
                let result = &agent.send(message).await.unwrap()["result"];
                let text = result["content"][0]["text"].as_str().unwrap();
                if result["isError"] == true { format!("Error: {text}") } else { text.to_string() }
            };

            let moved = call("update_task", json!({ "id": task.key(), "project": "web", "status": "doing" })).await;
            assert_eq!(moved, "Updated api#1 -> web#1, todo -> doing: Ship it");
            let saved = home.store().unwrap().get_task(task.id).unwrap();
            assert_eq!((saved.key(), saved.status.as_str()), ("web#1".into(), "doing"));
            assert_eq!(call("get_task", json!({ "id": "api#1" })).await, "Error: no task api#1 (#1 is web#1)");

            // An unknown project refuses the whole update, and says which projects there are.
            let args = json!({ "id": "web#1", "project": "nope", "status": "review", "title": "Renamed" });
            assert_eq!(call("update_task", args).await, r#"Error: no project "nope" (projects: api, web)"#);
            let kept = home.store().unwrap().get_task(task.id).unwrap();
            assert_eq!((kept.key(), kept.status.as_str(), kept.title.as_str()), ("web#1".into(), "doing", "Ship it"));

            // Blank, or the project it's already in, changes nothing and says nothing extra.
            assert_eq!(call("update_task", json!({ "id": "web#1", "project": " " })).await, "Updated web#1: Ship it");
            assert_eq!(call("update_task", json!({ "id": "web#1", "project": "WEB" })).await, "Updated web#1: Ship it");
        });
    }

    #[test]
    fn a_joined_board_takes_calls_from_a_client_that_never_initialized() {
        block_on(async {
            let (_host_dir, host, task) = board();
            let port = shared(host.clone()).await;
            let guest_dir = tempfile::tempdir().unwrap();
            std::fs::write(guest_dir.path().join(share::FILE), format!("join 127.0.0.1:{port}\n")).unwrap();
            let mut agent = Agent::start(Home::open(guest_dir.path().to_path_buf()).unwrap(), guest_dir.path());

            let reply = agent.send(comment(&task, stateless(Some("claude-code")))).await.unwrap();
            assert_eq!(reply["result"]["isError"], false, "{reply}");
            assert_eq!(authors(&host, &task), ["claude-code"]);
        });
    }

    #[test]
    fn comments_are_signed_with_the_name_a_client_initialized_with() {
        block_on(async {
            let (dir, home, task) = board();
            let mut agent = Agent::start(home.clone(), dir.path());
            let client = json!({ "name": "codex-mcp-client", "version": "1" });
            let params = json!({ "protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": client });
            agent.send(json!({ "jsonrpc": "2.0", "id": 0, "method": "initialize", "params": params })).await;
            agent.send(json!({ "jsonrpc": "2.0", "method": "notifications/initialized" })).await;

            let meta = json!({ "io.modelcontextprotocol/clientInfo": { "name": "from-meta", "version": "1" } });
            agent.send(comment(&task, meta)).await;
            assert_eq!(authors(&home, &task), ["codex-mcp-client"]);
        });
    }

    #[test]
    fn a_comment_over_http_from_a_client_that_gives_no_name_is_signed_agent() {
        block_on(async {
            let (_dir, home, task) = board();
            let port = shared(home.clone()).await;
            let reply = post(port, "add_comment", comment(&task, stateless(None))).await;

            assert!(reply.contains("Comment added"), "{reply}");
            assert_eq!(authors(&home, &task), ["agent"]);
        });
    }

    #[test]
    fn a_task_taken_into_doing_says_who_took_it() {
        block_on(async {
            let (dir, home, task) = board();
            let mut agent = Agent::start(home.clone(), dir.path());
            let next = call_message("next_task", json!({ "project": "api" }), stateless(Some("claude-code")));
            let taken = agent.send(next).await.unwrap();
            assert!(text(&taken).contains("status: doing, taken by claude-code"), "{taken}");

            // An edit by another agent leaves it with the one that took it; the list says who.
            let args = json!({ "id": task.key(), "status": "doing", "tags": "bug" });
            agent.send(call_message("update_task", args, stateless(Some("codex")))).await.unwrap();
            let list = call_message("list_tasks", json!({ "project": "api" }), stateless(None));
            let listed = agent.send(list).await.unwrap();
            assert!(text(&listed).contains("api#1 [doing by claude-code] Ship it"), "{listed}");

            // Handed back, it's no one's; moved into doing with update_task, it's the caller's.
            let back = json!({ "id": task.key(), "status": "todo" });
            agent.send(call_message("update_task", back, stateless(Some("claude-code")))).await.unwrap();
            assert_eq!(home.store().unwrap().get_task(task.id).unwrap().taken_by, None);
            let again = json!({ "id": task.key(), "status": "doing" });
            agent.send(call_message("update_task", again, stateless(Some("codex")))).await.unwrap();
            assert_eq!(home.store().unwrap().get_task(task.id).unwrap().taken_by.as_deref(), Some("codex"));
        });
    }

    #[test]
    fn a_handoff_saves_status_escalation_and_comment_in_one_call() {
        block_on(async {
            let (dir, home, task) = board();
            let mut agent = Agent::start(home.clone(), dir.path());
            let args = json!({ "id": task.key(), "status": "review", "escalated": true, "comment": HANDOFF });
            let reply = agent.send(call_message("update_task", args, stateless(Some("claude-code")))).await.unwrap();
            assert_eq!(reply["result"]["isError"], false, "{reply}");
            assert_eq!(text(&reply), "Updated api#1, todo -> review: Ship it\nComment added as claude-code.");

            // What a restarted board reads back, and an agent that asks.
            let store = home.store().unwrap();
            let saved = store.get_task(task.id).unwrap();
            assert_eq!(
                (saved.status.as_str(), saved.escalated, saved.human, saved.comments),
                ("review", true, false, 1)
            );
            let comments = store.list_comments(task.id).unwrap();
            assert_eq!((comments[0].author.as_str(), comments[0].body.as_str()), ("claude-code", HANDOFF));
            let get = call_message("get_task", json!({ "id": task.key() }), stateless(None));
            let shown = agent.send(get).await.unwrap();
            assert!(text(&shown).contains("status: review, escalated to the user"), "{shown}");
            assert!(text(&shown).contains("Next step: run cargo test"), "{shown}");

            // The user drags it back to todo for more work: the escalation ends, and an agent takes it.
            store.move_task(task.id, "todo", None).unwrap();
            let next = call_message("next_task", json!({ "project": "api" }), stateless(None));
            let taken = agent.send(next).await.unwrap();
            assert!(text(&taken).starts_with("Moved to doing:\napi#1 Ship it"), "{taken}");
            assert!(!text(&taken).contains("escalated"), "{taken}");
            assert_eq!(authors(&home, &task), ["claude-code"]);
        });
    }

    #[test]
    fn an_update_without_a_comment_replies_and_saves_as_before() {
        block_on(async {
            let (dir, home, task) = board();
            let mut agent = Agent::start(home.clone(), dir.path());
            let args = json!({ "id": task.key(), "status": "doing" });
            let reply = agent.send(call_message("update_task", args, stateless(None))).await.unwrap();
            assert_eq!(text(&reply), "Updated api#1, todo -> doing: Ship it");

            // A null comment is no comment.
            let args = json!({ "id": task.key(), "status": "review", "comment": null });
            let reply = agent.send(call_message("update_task", args, stateless(None))).await.unwrap();
            assert_eq!(text(&reply), "Updated api#1, doing -> review: Ship it");
            assert!(authors(&home, &task).is_empty());
        });
    }

    #[test]
    fn a_comment_that_is_empty_or_too_long_refuses_the_whole_update() {
        block_on(async {
            let (dir, home, task) = board();
            let mut agent = Agent::start(home.clone(), dir.path());
            let before = home.store().unwrap().changes().unwrap();
            // 8193 characters but 16386 bytes.
            let wide = "é".repeat(8193);
            for comment in ["", "  \n ", wide.as_str()] {
                let args = json!({ "id": task.key(), "status": "review", "escalated": true, "comment": comment });
                let reply = agent.send(call_message("update_task", args, stateless(None))).await.unwrap();
                assert_eq!(reply["result"]["isError"], true, "{reply}");
                assert!(text(&reply).starts_with("comment is "), "{reply}");

                let store = home.store().unwrap();
                let saved = store.get_task(task.id).unwrap();
                assert_eq!((saved.status.as_str(), saved.escalated), ("todo", false));
                assert!(store.list_comments(task.id).unwrap().is_empty());
                assert_eq!(store.changes().unwrap(), before, "not even the change counter moved");
            }
        });
    }

    #[test]
    fn a_handoff_is_signed_with_the_name_a_client_initialized_with() {
        block_on(async {
            let (dir, home, task) = board();
            let mut agent = Agent::start(home.clone(), dir.path());
            let client = json!({ "name": "codex-mcp-client", "version": "1" });
            let params = json!({ "protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": client });
            agent.send(json!({ "jsonrpc": "2.0", "id": 0, "method": "initialize", "params": params })).await;
            agent.send(json!({ "jsonrpc": "2.0", "method": "notifications/initialized" })).await;

            let meta = json!({ "io.modelcontextprotocol/clientInfo": { "name": "from-meta", "version": "1" } });
            let args = json!({ "id": task.key(), "comment": HANDOFF });
            agent.send(call_message("update_task", args, meta)).await;
            assert_eq!(authors(&home, &task), ["codex-mcp-client"]);
        });
    }

    #[test]
    fn a_handoff_over_http_from_a_client_that_gives_no_name_is_signed_agent() {
        block_on(async {
            let (_dir, home, task) = board();
            let port = shared(home.clone()).await;
            let args = json!({ "id": task.key(), "status": "review", "comment": HANDOFF });
            let reply = post(port, "update_task", call_message("update_task", args, stateless(None))).await;

            assert!(reply.contains("Comment added as agent."), "{reply}");
            assert_eq!(authors(&home, &task), ["agent"]);
            assert_eq!(home.store().unwrap().get_task(task.id).unwrap().status, "review");
        });
    }

    #[test]
    fn a_joined_board_signs_a_handoff_with_the_clients_name() {
        block_on(async {
            let (_host_dir, host, task) = board();
            let port = shared(host.clone()).await;
            let guest_dir = tempfile::tempdir().unwrap();
            std::fs::write(guest_dir.path().join(share::FILE), format!("join 127.0.0.1:{port}\n")).unwrap();
            let mut agent = Agent::start(Home::open(guest_dir.path().to_path_buf()).unwrap(), guest_dir.path());

            let args = json!({ "id": task.key(), "status": "review", "escalated": true, "comment": HANDOFF });
            let reply = agent.send(call_message("update_task", args, stateless(Some("claude-code")))).await.unwrap();
            assert_eq!(reply["result"]["isError"], false, "{reply}");
            assert_eq!(authors(&host, &task), ["claude-code"]);
            let saved = host.store().unwrap().get_task(task.id).unwrap();
            assert_eq!((saved.status.as_str(), saved.escalated), ("review", true));
        });
    }

    #[test]
    fn a_handoff_keeps_hidden_properties_hidden() {
        block_on(async {
            let (dir, home, blocker) = board();
            let store = home.store().unwrap();
            let project = store.find_project("api").unwrap();
            let waits = TaskPatch { waits_on: Some(blocker.key()), ..Default::default() };
            let task = store.create_task_in(project.id, "Then this", waits).unwrap();
            for property in ["waiting", "comments"] {
                store.set_property(property, false).unwrap();
            }
            let mut agent = Agent::start(home.clone(), dir.path());

            let args = json!({ "id": task.key(), "status": "review", "escalated": true, "comment": HANDOFF });
            let reply = agent.send(call_message("update_task", args, stateless(None))).await.unwrap();
            assert_eq!(text(&reply), "Updated api#2, todo -> review: Then this\nComment added as agent.");
            let get = call_message("get_task", json!({ "id": task.key() }), stateless(None));
            let shown = agent.send(get).await.unwrap();
            let shown = text(&shown);
            assert!(!shown.contains("Next step") && !shown.contains("Comments ("), "{shown}");
            assert!(!shown.contains("waits on") && shown.contains("escalated to the user"), "{shown}");
            assert_eq!(store.list_comments(task.id).unwrap().len(), 1, "hidden, not dropped");
        });
    }

    #[test]
    fn agents_set_see_and_take_a_tasks_priority() {
        block_on(async {
            let (dir, home, _) = board();
            let mut agent = Agent::start(home.clone(), dir.path());
            let mut call = async |tool: &str, args: Value| {
                let reply = agent.send(call_message(tool, args, stateless(None))).await.unwrap();
                (reply["result"]["isError"] == true, text(&reply).to_string())
            };
            let (_, created) =
                call("create_task", json!({ "title": "Fix login", "project": "api", "priority": "P1" })).await;
            assert_eq!(created, "Created api#2 in todo: Fix login");
            let (_, list) = call("list_tasks", json!({ "project": "api" })).await;
            assert!(list.contains("api#1 [todo] Ship it\napi#2 [todo] P1 Fix login"), "{list}");
            let (_, found) = call("list_tasks", json!({ "project": "api", "filter": "priority:<=P1" })).await;
            assert!(found.contains("api#2") && !found.contains("api#1"), "{found}");
            let (_, shown) = call("get_task", json!({ "id": "api#2" })).await;
            assert!(shown.contains("\nstatus: todo, priority: P1, created "), "{shown}");
            let waits = json!({ "title": "Then this", "project": "api", "priority": "P0", "waits_on": "api#1" });
            call("create_task", waits).await;
            let (_, waiting) = call("get_task", json!({ "id": "api#3" })).await;
            assert!(waiting.contains("\nstatus: todo (waits on #1), priority: P0, created "), "{waiting}");

            let (error, wrong) = call("update_task", json!({ "id": "api#1", "priority": "high" })).await;
            assert!(error && wrong.contains("P0 (highest)"), "{wrong}");
            let (_, taken) = call("next_task", json!({ "project": "api" })).await;
            assert!(taken.starts_with("Moved to doing:\napi#2 Fix login"), "P1 before none: {taken}");

            home.store().unwrap().set_property("priority", false).unwrap();
            let (_, hidden) = call("get_task", json!({ "id": "api#2" })).await;
            assert!(!hidden.contains("P1"), "{hidden}");
            let (_, list) = call("list_tasks", json!({ "project": "api" })).await;
            assert!(list.contains("api#2 [doing] Fix login") && !list.contains(" P"), "{list}");
            let (_, cleared) = call("update_task", json!({ "id": "api#2", "priority": "" })).await;
            assert_eq!(cleared, "Updated api#2: Fix login");
            assert_eq!(home.store().unwrap().get_task(2).unwrap().priority, None);
        });
    }

    #[test]
    fn create_task_and_update_task_take_an_optional_priority() {
        let router = Kanzo::tools();
        for tool in ["create_task", "update_task"] {
            let route = router.map.values().find(|r| r.attr.name == tool).unwrap();
            let schema = &route.attr.input_schema;
            assert_eq!(schema["properties"]["priority"]["type"], "string", "{tool}");
            assert!(!schema["required"].as_array().unwrap().iter().any(|r| r == "priority"), "{tool}");
        }
    }

    #[test]
    fn update_task_takes_an_optional_comment_and_escalation_and_the_tool_list_keeps_ten_tools() {
        let router = Kanzo::tools();
        assert_eq!(router.map.len(), 10);
        let route = router.map.values().find(|r| r.attr.name == "update_task").unwrap();
        let schema = &route.attr.input_schema;
        assert_eq!(schema["properties"]["comment"]["type"], "string");
        assert_eq!(schema["properties"]["escalated"]["type"], "boolean");
        let required = schema["required"].as_array().unwrap();
        assert!(!required.iter().any(|r| r == "comment" || r == "escalated"));
    }

    #[test]
    fn a_repo_linked_by_name_keeps_the_host_of_the_folders_remote() {
        let (_dir, home, _) = board();
        let images = home.images();
        let ctx = Ctx {
            home,
            cwd: None,
            repos: vec!["acme/api".into()],
            remotes: vec!["git@gitlab.com:acme/api.git".into()],
            images,
            host: Default::default(),
        };
        assert_eq!(ctx.remote("Acme/API"), "git@gitlab.com:acme/api.git");
        assert_eq!(ctx.remote("https://git.example.com/acme/api"), "https://git.example.com/acme/api");
        assert_eq!(ctx.remote("me/web"), "me/web");
    }

    #[test]
    fn when_every_project_is_archived_the_hint_still_names_this_repo() {
        let (_dir, home, task) = board();
        let store = home.store().unwrap();
        store.move_task(task.id, "done", None).unwrap();
        for p in store.list_projects().unwrap() {
            store.set_project_archived(&p.slug, true).unwrap();
        }
        let images = home.images();
        let ctx = Ctx {
            home,
            cwd: None,
            repos: vec!["me/new".into()],
            remotes: Vec::new(),
            images,
            host: Default::default(),
        };
        let hint = ctx.project(&store, None).unwrap_err().to_string();
        assert!(hint.contains(store::ALL_ARCHIVED), "{hint}");
        assert!(hint.contains("create_project and repo \"me/new\""), "{hint}");
    }
}
