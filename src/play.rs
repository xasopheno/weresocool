use crate::new::DEFAULT_SOCOOL;
use crate::watch::watch;
use crate::Error;
use std::io;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::Mutex;
use weresocool::interpretable::InputType::Filename;
use weresocool::manager::prepare_render_outside;
use weresocool::manager::RenderManager;
use weresocool::portaudio::create_portaudio_stream;
use weresocool::banner::were_so_cool_logo;

pub enum Play {
    Once,
    Watch,
}

pub fn play(filename: &String, cwd: PathBuf, play: Play, quiet: bool) -> Result<(), Error> {
    play_file(filename.to_owned(), cwd, play, quiet)?;
    Ok(())
}

pub fn play_file(filename: String, working_path: PathBuf, play: Play, quiet: bool) -> Result<(), Error> {
    match play {
        Play::Once => play_once(filename, working_path, quiet),
        Play::Watch => play_watch(filename, working_path, quiet),
    }
}

pub fn play_once(filename: String, working_path: PathBuf, quiet: bool) -> Result<(), Error> {
    if !quiet {
        were_so_cool_logo(Some("Playing"), Some(filename.clone()));
    }

    let (tx, rx) = std::sync::mpsc::channel::<bool>();
    let render_manager = Arc::new(Mutex::new(RenderManager::init(None, Some(tx), true, None)));

    let (render_voices, _ )= prepare_render_outside(Filename(&filename), Some(working_path))?;

    render_manager
        .lock()
        .unwrap()
        .push_render(render_voices, true);

    let mut stream = create_portaudio_stream(Arc::clone(&render_manager))?;

    stream.start()?;
    // rx.recv blocks until it receives data and
    // after that, the function will complete,
    // stream will be dropped, and the application
    // will exit.
    match rx.recv() {
        Ok(_) => {}
        Err(e) => {
            println!("{}", e);
            std::process::exit(1);
        }
    };
    Ok(())
}

fn play_watch(filename: String, working_path: PathBuf, quiet: bool) -> Result<(), Error> {
    maybe_create_file_if_needed(filename.clone(), working_path.clone());
    let render_manager = Arc::new(Mutex::new(RenderManager::init(None, None, false, None)));
    let (render_voices , _)= prepare_render_outside(Filename(&filename), Some(working_path.clone()))?;
    render_manager
        .lock()
        .unwrap()
        .push_render(render_voices, false);
    watch(filename, working_path, render_manager.clone(), quiet)?;
    let mut stream = create_portaudio_stream(Arc::clone(&render_manager))?;
    stream.start()?;
    std::thread::park();
    Ok(())
}

pub fn maybe_create_file_if_needed(filename: String, working_path: PathBuf) {
    let mut input = String::new();
    let path = working_path.join(filename.clone());
    if !path.exists() {
        println!("{filename} does not exist. Create it? (y/n)");

        io::stdin()
            .read_line(&mut input)
            .expect("Failed to read input");

        let input = input.trim();

        match input {
            "y" => {
                std::fs::write(path, DEFAULT_SOCOOL).expect("Unable to write file");
            }
            "n" => {
                println!("Aborting");
                std::process::exit(0);
            }
            _ => println!("Invalid input"),
        }
    }
}
