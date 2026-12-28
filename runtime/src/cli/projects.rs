//! The commands for projects: members, chat, tasks, repositories and sessions.

use std::{path::PathBuf, time::Duration};

use clap::Subcommand;
use serde_json::{Value, json};
use uuid::Uuid;

use super::{
    account,
    arguments::SESSION,
    friends,
    link::{Cli, Context, EARLIER, only, path, referred, said},
    print_json,
    render::{rows, short, text, titled},
    sessions, this_session,
};
use crate::{
    Error, Result,
    ids::{refers_to, short_id},
    projects::{
        Action, Issue, Snapshot, TaskChange,
        providers::{GitHubState, RepositoryList},
    },
};

#[derive(clap::Args)]
pub(super) struct Arguments {
    #[arg(
        long = "project",
        value_name = "PROJECT",
        global = true,
        help = "The project: its name, its ID or the end of its ID that `kodosi project list` shows. The default is the project of this session"
    )]
    pub(super) project: Option<String>,
    #[command(subcommand)]
    pub(super) action: ProjectAction,
}
#[derive(Subcommand)]
pub(super) enum ProjectAction {
    /// List your projects and pending project invitations.
    List,
    /// Create a new project.
    Create {
        name: String,
        #[arg(
            long,
            help = "Use this folder for new project sessions on this computer"
        )]
        directory: Option<PathBuf>,
    },
    /// Rename the project.
    Rename { name: String },
    /// Delete the project (its sessions keep running).
    Delete,
    /// Invite a friend to the project.
    Invite { friend: String },
    /// Accept a project invitation.
    Accept {
        #[arg(help = INVITATION)]
        name: String,
    },
    /// Reject a project invitation.
    Reject {
        #[arg(help = INVITATION)]
        name: String,
    },
    /// Remove a member from the project.
    RemoveMember {
        /// Friend username or user ID from `kodosi project context`.
        member: String,
    },
    /// Leave the project.
    Leave,
    /// Show the project's details, members, sessions, tasks, and repositories.
    Context,
    /// Open the project in the Kodosi app.
    Show,
    /// Read the project's chat.
    Read {
        /// Only show messages after this position.
        #[arg(long)]
        since: Option<u64>,
        /// Only show messages before this position.
        #[arg(long)]
        before: Option<u64>,
    },
    /// Post a message to the project's chat.
    Post {
        text: String,
        /// Name of the posting agent (e.g., Claude Code).
        #[arg(long)]
        agent: Option<String>,
    },
    /// Delete a message you or your agent posted (members see a deleted placeholder).
    DeleteMessage {
        /// Message ID or short ID from `kodosi project read`.
        message: String,
    },
    /// Clear the existing project chat on all your devices. Other members keep it.
    Clear,
    /// Wait for new activity in the project.
    Wait {
        /// Maximum wait time in seconds.
        #[arg(long, default_value_t = 60)]
        timeout: u64,
        /// Wait for activity after this sequence number.
        #[arg(long)]
        after: Option<u64>,
    },
    /// Give your friends in the project full control of a session. Defaults to this session.
    Share {
        #[arg(help = SESSION)]
        session: Option<String>,
    },
    /// Remove a session from its project (defaults to this session).
    Unshare {
        #[arg(help = SESSION)]
        session: Option<String>,
    },
    /// Manage project tasks.
    #[command(subcommand)]
    Task(TaskAction),
    /// Manage project repositories.
    #[command(subcommand)]
    Repo(RepoAction),
}
#[derive(Subcommand)]
pub(super) enum TaskAction {
    /// List project tasks.
    List {
        /// Only list open, unclaimed tasks.
        #[arg(long)]
        available: bool,
    },
    /// Create a new unclaimed task.
    Create {
        title: String,
        /// Task description.
        #[arg(long, default_value = "")]
        description: String,
        /// Link a project repository by name or URL from `kodosi project repo list`.
        /// Repeat for more repositories.
        #[arg(long = "repo")]
        repositories: Vec<String>,
        /// Also open this task as an issue in the specified project repository (kept in sync).
        #[arg(long)]
        issue: Option<String>,
    },
    /// Claim a task.
    Claim {
        #[arg(help = TASK)]
        task: String,
    },
    /// Release a claimed task back to the pool.
    Release {
        #[arg(help = TASK)]
        task: String,
    },
    /// Close a task.
    Close {
        #[arg(help = TASK)]
        task: String,
        /// Result summary or pull request URL.
        #[arg(long)]
        note: Option<String>,
    },
    /// Reopen a closed task.
    Reopen {
        #[arg(help = TASK)]
        task: String,
    },
    /// Import a GitHub or Gitea issue as a synced project task.
    Import {
        #[arg(help = REPOSITORY)]
        repository: String,
        number: u64,
    },
}
#[derive(Subcommand)]
pub(super) enum RepoAction {
    /// List linked repositories.
    List {
        /// List repositories available to add (local session origins and your GitHub repos).
        #[arg(long)]
        available: bool,
    },
    /// Link a repository (defaults to the current directory's git origin).
    Add {
        /// Repository URL, or a name from `kodosi project repo list --available`.
        repository: Option<String>,
        /// Use the git origin of the checkout in this directory.
        #[arg(long)]
        directory: Option<PathBuf>,
        /// Hosting provider (github or gitea) when it cannot be inferred from the URL.
        #[arg(long)]
        provider: Option<String>,
    },
    /// List open issues in a linked repository.
    Issues {
        #[arg(help = REPOSITORY)]
        repository: String,
    },
}

/// The event that lists them.
const PROJECTS: &str = "projects.snapshot";
const INVITATION: &str =
    "The project of the invitation, by the name that `kodosi project list` shows";
const TASK: &str =
    "The task: its title, its ID or the end of its ID that `kodosi project task list` shows";
const REPOSITORY: &str =
    "The repository: its name or address that `kodosi project repo list` shows";

fn this_agent(context: &Context) -> Option<String> {
    if std::env::var_os(crate::dosi::TOKEN_VARIABLE).is_some() {
        return Some("Dosi".to_owned());
    }
    let id = Uuid::parse_str(&this_session()?).ok()?;
    let program = context.session(id).ok()?["program"].as_str()?;
    crate::agents::Agent::named(program).map(|agent| agent.label().to_owned())
}

pub(super) async fn run(args: Arguments, cli: &mut Cli) -> Result<()> {
    use ProjectAction as Do;
    let project = match &args.action {
        Do::List
        | Do::Create { .. }
        | Do::Accept { .. }
        | Do::Reject { .. }
        | Do::Unshare { .. } => String::new(),
        _ => resolved(cli, args.project.as_deref()).await?,
    };
    let project = project.as_str();
    let mut done = "Done.";
    let command = match args.action {
        Do::List => {
            refresh(cli).await?;
            let catalog = cli.context.latest(PROJECTS);
            return cli.show(catalog, &listed(catalog));
        }
        Do::Create { name, directory } => {
            let folder = directory.as_deref().map(path).transpose()?;
            crate::check::directory(&folder, "folder")?;
            if directory.is_some_and(|path| !path.is_dir()) {
                return Err(Error::Invalid("Choose a folder for the project.".into()));
            }
            let created = cli
                .request(json!({"type":"project.create","name":name}))
                .await?;
            if let Some(folder) = folder {
                cli.request(json!({"type":"folders.project","projectId":created["requestId"],"path":folder}))
                    .await
                    .map_err(|error| Error::Other(format!("Created the project. Could not save its folder. {error}")))?;
            }
            return cli.show(&created, "Done.");
        }
        Do::Rename { name } => json!({"type":"project.rename","projectId":project,"name":name}),
        Do::Delete => json!({"type":"project.delete","projectId":project}),
        Do::Invite { friend } => {
            let user = friends::id(cli, &friend).await?;
            json!({"type":"project.invite","projectId":project,"userId":user})
        }
        Do::Accept { name } => answer(cli, "project.invitation.accept", &name).await?,
        Do::Reject { name } => answer(cli, "project.invitation.reject", &name).await?,
        Do::RemoveMember { member } => {
            let user = match Uuid::parse_str(&member) {
                Ok(_) => member,
                Err(_) => friends::id(cli, &member).await?,
            };
            json!({"type":"project.removeMember","projectId":project,"userId":user})
        }
        Do::Leave => json!({"type":"project.leave","projectId":project}),
        Do::Context => return show_context(cli, project).await,
        Do::Show => {
            done = "The Kodosi app shows the project when it is open.";
            json!({"type":"project.show","projectId":project})
        }
        Do::Read { since, before } => {
            let mut snapshot = content(cli, project, before).await?;
            if let Some(after) = since {
                snapshot.messages.retain(|message| message.position > after);
            }
            let text = read_text(&snapshot, since, before);
            return cli.show(&json!(snapshot), &text);
        }
        Do::Post { text, agent } => {
            let action = Action::Post {
                text,
                agent: agent.or_else(|| this_agent(&cli.context)),
                terminal_id: this_session(),
                drafted: false,
            };
            return act(cli, project, action).await;
        }
        Do::DeleteMessage { message } => {
            let snapshot = content(cli, project, None).await?;
            let message_id = message_id(&snapshot, &message)?;
            return act(cli, project, Action::DeleteMessage { message_id }).await;
        }
        Do::Clear => return act(cli, project, Action::ClearConversation).await,
        Do::Wait { timeout, after } => return wait(cli, project, after, timeout).await,
        Do::Share { session } => return share_session(cli, Some(project), session).await,
        Do::Unshare { session } => return share_session(cli, None, session).await,
        Do::Task(action) => return tasks(cli, project, action).await,
        Do::Repo(action) => return repositories(cli, project, action).await,
    };
    let words = |_: &Value, context: &Context| {
        account::unapproved(context).unwrap_or_else(|| done.to_owned())
    };
    cli.run(command, words).await
}

async fn refresh(cli: &mut Cli) -> Result<()> {
    cli.request(json!({"type":"project.list"})).await?;
    if cli.context.latest(PROJECTS).is_null() {
        return Err(Error::Other("Kodosi did not list the projects.".into()));
    }
    Ok(())
}

pub(super) async fn id(cli: &mut Cli, reference: &str) -> Result<String> {
    resolved(cli, Some(reference)).await
}

/// The project that a person names, or else the one of this session, from the list that the host
/// has or from a new one.
async fn resolved(cli: &mut Cli, reference: Option<&str>) -> Result<String> {
    if let Some(Ok(id)) = resolve(reference, &cli.context) {
        return Ok(id);
    }
    refresh(cli).await?;
    resolve(reference, &cli.context).ok_or(Error::Stale)?
}

fn resolve(reference: Option<&str>, context: &Context) -> Option<Result<String>> {
    let projects = context.latest(PROJECTS)["projects"].as_array()?;
    if let Some(reference) = reference {
        let matches = referred(projects, ("id", "name"), reference);
        let found = only(&matches, "project", reference, "kodosi project list");
        return Some(found.map(str::to_owned));
    }
    let here = this_session().and_then(|id| {
        let mut sessions = context.sessions();
        sessions.find(|session| session["id"] == *id)?["projectId"].as_str()
    });
    let only_one = match projects.as_slice() {
        [project] => project["id"].as_str(),
        _ => None,
    };
    let found = here.or(only_one).map(str::to_owned).ok_or_else(|| {
        Error::Invalid(
            "Choose a project with --project, or run this command inside one of its sessions."
                .into(),
        )
    });
    Some(found)
}

async fn answer(cli: &mut Cli, operation: &str, reference: &str) -> Result<Value> {
    refresh(cli).await?;
    let named = rows(cli.context.latest(PROJECTS), "invitations").filter(|invitation| {
        let text = |key: &str| invitation[key].as_str().unwrap_or_default();
        invitation["id"] == reference
            || refers_to(reference, text("projectId"), text("projectName"))
    });
    let matches: Vec<_> = named
        .filter_map(|invitation| invitation["id"].as_str())
        .collect();
    let id = only(&matches, "invitation", reference, "kodosi project list")?;
    Ok(json!({"type":operation,"invitationId":id}))
}

async fn show_context(cli: &mut Cli, project: &str) -> Result<()> {
    refresh(cli).await?;
    let snapshot = content(cli, project, None).await?;
    let mut listed = rows(cli.context.latest(PROJECTS), "projects")
        .find(|listed| listed["id"] == *project)
        .cloned()
        .ok_or(Error::NotFound)?;
    let members = listed["members"].take();
    let sessions = cli.context.sessions();
    let sessions = sessions.filter(|session| session["projectId"] == *project);
    print_json(&json!({
        "project":listed,"members":members,"sessions":sessions.collect::<Vec<_>>(),
        "currentSessionId":this_session(),"tasks":snapshot.tasks,
        "repositories":snapshot.repositories,"sequence":snapshot.sequence
    }))
}

async fn share_session(cli: &mut Cli, project: Option<&str>, chosen: Option<String>) -> Result<()> {
    let reference = chosen
        .or_else(this_session)
        .ok_or_else(|| Error::Invalid("Choose a session.".into()))?;
    let id = cli.context.session_id(&reference)?;
    sessions::published(cli, id).await;
    let session = cli.context.session(id)?;
    let mut command = cli.context.for_session("session.attachProject", id)?;
    command["projectId"] = json!(project);
    command["expectedProjectId"] = json!(session["projectId"]);
    command["expectedUserIds"] = json!(session["sharedWith"]);
    let words = match project {
        Some(_) => "The session is shared with the project.",
        None => "The session is no longer shared with a project.",
    };
    cli.run(command, said(words)).await
}

async fn wait(cli: &mut Cli, project: &str, after: Option<u64>, seconds: u64) -> Result<()> {
    let snapshot = content(cli, project, None).await?;
    if seconds == 0 || seconds > 3600 {
        return Err(Error::Invalid(
            "Use a wait timeout from 1 to 3600 seconds.".into(),
        ));
    }
    let after = after.unwrap_or(snapshot.sequence);
    if snapshot.sequence > after {
        return print_json(&json!(snapshot));
    }
    let next = tokio::time::timeout(Duration::from_secs(seconds), async {
        loop {
            let content = cli.until("project.snapshot").await?["content"].take();
            let sequence = content["sequence"].as_u64();
            if content["projectId"] == project && sequence.is_some_and(|sequence| sequence > after)
            {
                return Ok::<_, Error>(content);
            }
        }
    });
    match next.await {
        Ok(content) => print_json(&content?),
        Err(_) => print_json(&json!({
            "projectId": project,
            "sequence": after,
            "timedOut": true,
            "afterSeconds": seconds,
        })),
    }
}

async fn tasks(cli: &mut Cli, project: &str, action: TaskAction) -> Result<()> {
    let snapshot = content(cli, project, None).await?;
    let (reference, change, note) = match action {
        TaskAction::List { available } => {
            let tasks = snapshot.tasks.iter();
            let tasks = tasks
                .filter(|task| !available || (!task.closed && task.assigned_to.is_none()))
                .collect::<Vec<_>>();
            let lines = tasks.iter().map(|task| {
                let state = if task.closed {
                    "done"
                } else if task.assigned_to.is_some() {
                    "in progress"
                } else {
                    "up for grabs"
                };
                format!("{}  {state}  {}", short_id(&task.id), task.title)
            });
            let lines: Vec<_> = lines.collect();
            return cli.show(&json!({"tasks":tasks}), &lines.join("\n"));
        }
        TaskAction::Create {
            title,
            description,
            repositories,
            issue,
        } => {
            let id = |reference: &String| repository_id(&snapshot, reference);
            let action = Action::CreateTask {
                title,
                description,
                repository_ids: repositories.iter().map(id).collect::<Result<_>>()?,
                terminal_id: this_session(),
                issue_repository_id: issue.as_ref().map(id).transpose()?,
            };
            return act(cli, project, action).await;
        }
        TaskAction::Import { repository, number } => {
            let repository_id = repository_id(&snapshot, &repository)?;
            let action = Action::ImportIssue {
                repository_id,
                number,
            };
            return act(cli, project, action).await;
        }
        TaskAction::Claim { task } => (task, TaskChange::Claim, None),
        TaskAction::Release { task } => (task, TaskChange::Release, None),
        TaskAction::Close { task, note } => (task, TaskChange::Close, note),
        TaskAction::Reopen { task } => (task, TaskChange::Reopen, None),
    };
    let tasks = snapshot.tasks.iter();
    let tasks = tasks.map(|task| (task.id.as_str(), task.title.as_str()));
    let matching = crate::ids::referred(&reference, tasks);
    let task = only(&matching, "task", &reference, "kodosi project task list")?;
    let action = Action::UpdateTask {
        task_id: task.to_owned(),
        change,
        note,
        terminal_id: this_session(),
    };
    act(cli, project, action).await
}

async fn repositories(cli: &mut Cli, project: &str, action: RepoAction) -> Result<()> {
    let action = match action {
        RepoAction::List { available } => {
            let linked = content(cli, project, None).await?.repositories;
            if available {
                let mut choices = repository_choices(cli, project).await?;
                choices.repositories.retain(|choice| {
                    let mut linked = linked.iter();
                    !linked.any(|own| own.url.eq_ignore_ascii_case(&choice.url))
                });
                return cli.show(&json!(choices), &choices_text(&choices));
            }
            let lines = linked
                .iter()
                .map(|own| format!("{}  {}", own.name, own.url));
            let lines: Vec<_> = lines.collect();
            return cli.show(&json!({"repositories":linked}), &lines.join("\n"));
        }
        RepoAction::Issues { repository } => {
            let snapshot = content(cli, project, None).await?;
            let repository_id = repository_id(&snapshot, &repository)?;
            Action::Issues { repository_id }
        }
        RepoAction::Add {
            repository: Some(name),
            ..
        } if !name.contains(':') => {
            let choices = repository_choices(cli, project).await?.repositories;
            let named = choices
                .iter()
                .filter(|own| own.name.eq_ignore_ascii_case(&name));
            let matching: Vec<_> = named.map(|choice| choice.url.as_str()).collect();
            let list = "kodosi project repo list --available";
            let url = only(&matching, "repository", &name, list)?.to_owned();
            Action::AddRepository {
                url,
                provider: None,
            }
        }
        RepoAction::Add {
            repository: Some(url),
            provider,
            ..
        } => Action::AddRepository { url, provider },
        RepoAction::Add {
            repository: None,
            directory,
            provider,
        } => {
            let folder = directory.unwrap_or_else(|| ".".into());
            let url = crate::git::origin(&folder).await.ok_or_else(|| {
                Error::Invalid(
                    "Choose a repository URL or a working folder with an origin remote.".into(),
                )
            })?;
            Action::AddRepository { url, provider }
        }
    };
    act(cli, project, action).await
}

async fn repository_choices(cli: &mut Cli, project: &str) -> Result<RepositoryList> {
    let command = json!({"type":"repositories.list","projectId":project});
    let mut answer = cli.request(command).await?;
    Ok(serde_json::from_value(answer["repositories"].take())?)
}

fn choices_text(list: &RepositoryList) -> String {
    let lines = list.repositories.iter().map(|choice| {
        let private = if choice.private { "  private" } else { "" };
        format!("{}  {}{private}", choice.name, choice.url)
    });
    let mut lines: Vec<_> = lines.collect();
    if lines.is_empty() {
        lines.push("No repositories to add.".to_owned());
    }
    let hint = match list.github {
        GitHubState::Ready => None,
        GitHubState::SignedOut => Some("Run `gh auth login` to list your GitHub repositories too."),
        GitHubState::Missing => Some("Install GitHub CLI to list your GitHub repositories too."),
    };
    lines.extend(hint.map(str::to_owned));
    lines.join("\n")
}

fn repository_id(snapshot: &Snapshot, reference: &str) -> Result<String> {
    let named = snapshot
        .repositories
        .iter()
        .filter(|own| refers_to(reference, &own.id, &own.name) || own.url == reference);
    let matching: Vec<_> = named.map(|own| own.id.as_str()).collect();
    let list = "kodosi project repo list";
    only(&matching, "repository", reference, list).map(str::to_owned)
}

fn message_id(snapshot: &Snapshot, reference: &str) -> Result<String> {
    if Uuid::parse_str(reference).is_ok() {
        return Ok(reference.to_owned());
    }
    let messages = snapshot.messages.iter();
    let messages = messages.map(|message| (message.id.as_str(), ""));
    let matching = crate::ids::referred(reference, messages);
    only(&matching, "message", reference, "kodosi project read").map(str::to_owned)
}

fn read_text(snapshot: &Snapshot, since: Option<u64>, before: Option<u64>) -> String {
    if snapshot.messages.is_empty() {
        let none = match (since, before) {
            (Some(_), _) => "No newer messages.",
            (None, Some(_)) => "No older messages.",
            (None, None) => "No messages. Post one: kodosi project post <text>",
        };
        return none.to_owned();
    }
    let lines = snapshot.messages.iter().map(|message| {
        let id = short_id(&message.id);
        let (author, text) = (&message.author_name, &message.text);
        match &message.agent {
            _ if message.deleted => format!("{id}  Message deleted"),
            Some(agent) => format!("{id}  {author} · {agent}: {text}"),
            None => format!("{id}  {author}: {text}"),
        }
    });
    lines.collect::<Vec<_>>().join("\n")
}

fn listed(catalog: &Value) -> String {
    let projects = rows(catalog, "projects").map(|project| {
        let unread = if project["unread"] == true {
            "new messages"
        } else {
            ""
        };
        [
            text(project, "name"),
            unread.to_owned(),
            short(project, "id"),
        ]
    });
    let projects = titled(["PROJECT", "", "ID"], projects);
    let mut lines = vec![
        projects
            .unwrap_or_else(|| "No projects. Make one: kodosi project create <name>".to_owned()),
    ];
    lines.extend(rows(catalog, "invitations").map(|invitation| {
        let (inviter, name) = (
            text(invitation, "inviterName"),
            text(invitation, "projectName"),
        );
        format!("{inviter} invited you to {name}: kodosi project accept \"{name}\"")
    }));
    lines.join("\n")
}

async fn act(cli: &mut Cli, project: &str, action: Action) -> Result<()> {
    let result = call(cli, project, action).await?;
    if !result["issues"].is_null() {
        let issues: Vec<Issue> = serde_json::from_value(result["issues"].clone())?;
        let lines = issues.iter().map(|issue| {
            let state = if issue.closed { "closed" } else { "open" };
            format!("#{}  {state}  {}", issue.number, issue.title)
        });
        let lines: Vec<_> = lines.collect();
        return cli.show(&result["issues"], &lines.join("\n"));
    }
    let done = match result["result"]["itemId"].as_str() {
        Some(id) => format!("Done. {}", short_id(id)),
        None => "Done.".to_owned(),
    };
    cli.show(&result, &done)
}

async fn content(cli: &mut Cli, project: &str, before: Option<u64>) -> Result<Snapshot> {
    let mut read = call(cli, project, Action::Read { before }).await?;
    Ok(serde_json::from_value(read["content"].take())?)
}

/// What came back, with the older messages that it asked for or else the project as it is now.
async fn call(cli: &mut Cli, project: &str, action: Action) -> Result<Value> {
    let shown = match action {
        Action::Read { before: Some(_) } => EARLIER,
        _ => project,
    };
    let command = json!({"type":"project.act","projectId":project,"action":action});
    let done = command["action"]["type"].clone();
    let mut result = cli.request(command).await?;
    result["action"] = done;
    let content = &cli.context.latest(shown)["content"];
    Ok(json!({"content":content,"issues":result["issues"],"result":result}))
}
