use crate::Error;
use colored::*;
use notify::{Config, RecommendedWatcher, RecursiveMode, Watcher};
use std::io;
use std::io::Write;
use std::path::Path;
use std::path::PathBuf;
use std::sync::mpsc::channel;
use std::sync::Arc;
use std::sync::Mutex;
use weresocool::interpretable::InputType::Filename;
use weresocool::manager::prepare_render_outside;
use weresocool::manager::RenderManager;
use weresocool::banner::were_so_cool_logo;

pub fn watch(
    filename: String,
    working_path: PathBuf,
    render_manager: Arc<Mutex<RenderManager>>,
    quiet: bool,
) -> Result<(), Error> {
    if !quiet {
        were_so_cool_logo(Some("Watching"), Some(filename.clone()));
    }

    let path = Path::new(&working_path).join(Path::new(&filename));

    std::thread::spawn(move || -> Result<(), Error> {
        loop {
            let (tx, rx) = channel();

            let mut watcher = RecommendedWatcher::new(tx, Config::default()).unwrap();

            watcher.watch(path.as_ref(), RecursiveMode::NonRecursive)?;

            if let Ok(_event) = rx.recv() {
                std::thread::sleep(std::time::Duration::from_millis(100));

                render(&filename, &working_path, &render_manager);
            }
        }
    });

    Ok(())
}

fn render(filename: &str, working_path: &Path, render_manager: &Arc<Mutex<RenderManager>>) {
    let start = std::time::Instant::now();
    let render_voices =
        match prepare_render_outside(Filename(filename), Some(working_path.to_path_buf())) {
            Ok(result) => Some(result),
            Err(error) => {
                println!("{}", error);
                None
            }
        };
    weresocool_shared::timing_print!("[watch] prepare_render_outside: {:?}", start.elapsed());

    if let Some((voices, _)) = render_voices {
        let lock_start = std::time::Instant::now();
        render_manager.lock().unwrap().push_render(voices, false);
        weresocool_shared::timing_print!("[watch] lock + push_render: {:?}", lock_start.elapsed());

        print!(
            "{} ",
            "* ".truecolor(rand::random::<u8>(), rand::random::<u8>(), rand::random::<u8>())
                .bold()
        );
        io::stdout().flush().unwrap();
    }
}
