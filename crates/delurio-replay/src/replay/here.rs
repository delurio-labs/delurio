//! A run walked on this machine (F(cli.replay) `walkingHere`): the engine's program walks the flows, their results are
//! printed and kept here as those of the tunnel are, and the panel is given the report alone.

use tokio::io::{AsyncBufReadExt as _, BufReader};

use super::*;
use crate::engine::{Ended, Said, Work};
use crate::panel::NoAnswer;

/// how long an interrupted run's end is given to reach the panel
const LAST_WORD: Duration = Duration::from_secs(5);

/// What sends to the panel: a thread, since the panel is asked with blocking calls.
struct Reporter {
    panel: Panel,
    token: String,
    /// the run's address at the panel
    run: String,
}

impl Reporter {
    /// Sends one thing, again where that may help. What does not arrive is said and stops nothing: how the app does is
    /// known on this machine.
    fn sent(&self, what: &str, send: impl Fn(&Panel, &str) -> Result<Answer, NoAnswer>) {
        let mut why = String::new();
        for wait in [0, 2, 8] {
            std::thread::sleep(Duration::from_secs(wait));
            match send(&self.panel, &self.token) {
                Ok(answer) if answer.is_ok() => return,
                Ok(answer) => {
                    let code = answer.text("error").or_else(|| answer.text("code")).unwrap_or_default();
                    why = format!("the panel answered {} {}", answer.status, report::plain(code));
                    // what it refused it refuses again
                    if answer.status < 500 && answer.status != 429 {
                        break;
                    }
                }
                Err(e) => why = e.to_string(),
            }
        }
        eprintln!("delurio replay: {what} did not reach the panel: {}", why.trim_end());
    }

    /// a flow's pictures, and then its result, which names them
    fn flow(&self, flow: &engine::Report) {
        let name = report::plain(&flow.flow);
        let at = format!("{}/flows/{}", self.run, segment(&flow.flow));
        for p in &flow.pictures {
            let body = serde_json::json!({ "type": p.kind, "data": p.data });
            let at = format!("{at}/pictures/{}", segment(&p.sha256));
            self.sent(&format!("a picture of {name}"), |panel, token| panel.put_json(&at, token, &body));
        }
        let body = serde_json::json!({ "entries": flow.entries });
        self.sent(&format!("the report of {name}"), |panel, token| panel.put_json(&at, token, &body));
    }

    fn end(&self, ended: &Ended) {
        let body =
            ended.failure.as_ref().map_or_else(|| serde_json::json!({}), |f| serde_json::json!({ "failure": f }));
        let at = format!("{}/finish", self.run);
        self.sent("the end of the run", |panel, token| panel.post_json(&at, token, &body));
    }

    /// Takes what is to be sent, in its order, until no more can come; the second end says that all of it went.
    fn start(self) -> (std::sync::mpsc::Sender<Said>, oneshot::Receiver<()>) {
        let (tx, said) = std::sync::mpsc::channel::<Said>();
        let (over, done) = oneshot::channel();
        std::thread::spawn(move || {
            for each in said {
                match each {
                    Said::Report(flow) => self.flow(&flow),
                    Said::End(ended) => self.end(&ended),
                    // this machine's alone: it has the addresses, and the pictures nobody asked to send
                    Said::Result(_) => {}
                }
            }
            let _ = over.send(());
        });
        (tx, done)
    }
}

/// a text as one segment of a path
fn segment(text: &str) -> String {
    let mut url = Url::parse("http://x").expect("the address is a valid URL");
    url.path_segments_mut().expect("an http address has a path").push(text);
    url.path().trim_start_matches('/').to_string()
}

/// A folder of this replay's own, gone with it.
struct Scratch(PathBuf);

impl Scratch {
    fn new() -> std::io::Result<Self> {
        let mut id = [0; 8];
        getrandom::fill(&mut id).map_err(std::io::Error::other)?;
        let at = std::env::temp_dir().join(format!("delurio-here-{:x}", u64::from_ne_bytes(id)));
        let mut folder = std::fs::DirBuilder::new();
        #[cfg(unix)]
        std::os::unix::fs::DirBuilderExt::mode(&mut folder, 0o700);
        folder.create(&at)?;
        Ok(Self(at))
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// The browser on the PATH, where `CHROME` names none: the engine looks for Playwright's itself.
fn chromium() -> Option<String> {
    if std::env::var("CHROME").is_ok_and(|c| !c.is_empty()) {
        return None;
    }
    let path = std::env::var_os("PATH")?;
    let names = ["chromium", "chromium-browser", "google-chrome-stable", "google-chrome"];
    let mut all = names.iter().flat_map(|n| std::env::split_paths(&path).map(move |p| p.join(n)));
    all.find(|p| p.is_file()).map(|p| p.to_string_lossy().into_owned())
}

/// Walks the app until the engine's program is done.
pub(super) async fn walk(job: &Job<'_>, program: &Path, run: &Run, interrupts: &mut Interrupts) -> End {
    let Some(reporting) = &run.report else {
        return End::Not("the panel takes no run walked on this machine yet: leave out --here".into());
    };
    let scratch = match Scratch::new() {
        Ok(s) => s,
        Err(e) => return End::Not(format!("no folder could be made for the engine: {e}")),
    };
    let work = Work {
        root: job.root.clone(),
        out: scratch.0.clone(),
        chrome: chromium(),
        // one core is the app's
        parallel: std::thread::available_parallelism().map_or(1, |n| (n.get() - 1).clamp(1, 8)),
        allow: job.allowed.list().iter().map(ToString::to_string).collect(),
        pictures: job.asked.pictures,
        flows: job.sent.flows.clone(),
    };
    let (mut group, out) = match engine::start(program, &work) {
        Ok(started) => started,
        Err(why) => return End::Not(why),
    };
    let reporter = Reporter {
        panel: job.panel.clone(),
        token: reporting.token.clone(),
        run: format!("{}/cli/replays/{}", job.panel.origin, segment(&run.id)),
    };
    let (reports, all_sent) = reporter.start();
    let mut lines = BufReader::new(out).lines();
    let mut results = BTreeMap::new();
    let end = loop {
        tokio::select! {
            line = lines.next_line() => {
                let Ok(Some(line)) = line else { break End::Not("the engine ended before it was done".into()) };
                match serde_json::from_str::<Said>(&line) {
                    Ok(Said::Result(result)) if job.sent.names.contains_key(&result.binding) => {
                        said(&result, job);
                        results.insert(result.binding.clone(), result.outcome);
                    }
                    Ok(Said::Result(_)) => {}
                    Ok(Said::End(ended)) => {
                        let end = verdict(&job.sent.names, &results, ended.failure.as_deref());
                        let _ = reports.send(Said::End(ended));
                        break end;
                    }
                    Ok(flow) => drop(reports.send(flow)),
                    Err(_) => break End::Not("the engine said something this delurio does not read".into()),
                }
            }
            () = interrupts.came() => {
                // as a tunnel that is closed ends its run at once
                let _ = reports.send(Said::End(Ended { failure: Some("APP_UNREACHABLE".into()) }));
                break End::Interrupted;
            }
        }
    };
    group.end().await;
    drop(reports);
    if end == End::Interrupted {
        let _ = tokio::time::timeout(LAST_WORD, all_sent).await;
        return end;
    }
    tokio::select! {
        _ = all_sent => end,
        () = interrupts.came() => End::Interrupted,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_id_is_one_segment_of_a_path() {
        for (id, segment_of_it) in [("shop.pay", "shop.pay"), ("a/b?c#d", "a%2Fb%3Fc%23d"), ("ö", "%C3%B6")] {
            assert_eq!(segment(id), segment_of_it);
        }
    }

    #[test]
    fn a_scratch_folder_is_gone_with_its_replay() {
        let scratch = Scratch::new().unwrap();
        let at = scratch.0.clone();
        std::fs::write(at.join("x"), "x").unwrap();
        drop(scratch);
        assert!(!at.exists());
    }
}
