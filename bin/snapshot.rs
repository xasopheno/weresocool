use difference::{Changeset, Difference};
use std::io::Write;
use weresocool::testing::{
    generate_test_table, read_test_table_from_json_file, write_test_table_to_json_file, TestTable,
};
use weresocool_shared::Settings;

fn main() {
    Settings::init_test();
    println!("\nHello Danny's WereSoCool Tests");
    let should_rehash = std::env::args().any(|x| x == "--rehash");

    let test_table = generate_test_table();

    if should_rehash {
        write_test_table_to_json_file(&test_table);
        println!("TestsSoRehashed");
    } else {
        let decoded = read_test_table_from_json_file();

        if test_table == decoded {
            println!("All Snapshot Tests Passed");
        } else {
            show_difference(&decoded, &test_table);
            panic!()
        }
    }
}

#[allow(unused_must_use)]
pub fn show_difference(tt1: &TestTable, tt2: &TestTable) {
    let Changeset { diffs, .. } = Changeset::new(
        &serde_json::to_string_pretty(&tt1).unwrap(),
        &serde_json::to_string_pretty(&tt2).unwrap(),
        "\n",
    );

    let mut terminal = term::stdout().unwrap();

    for i in 0..diffs.len() {
        match diffs.get(i).unwrap() {
            Difference::Same(x) => {
                terminal.reset().unwrap();
                writeln!(terminal, " {x}");
            }
            Difference::Add(x) => {
                if let Difference::Rem(y) = diffs.get(i - 1).unwrap() {
                    terminal.fg(term::color::GREEN).unwrap();
                    write!(terminal, "+");
                    let Changeset { diffs, .. } = Changeset::new(y, x, " ");
                    for c in diffs {
                        match c {
                            Difference::Same(ref z) => {
                                terminal.fg(term::color::GREEN).unwrap();
                                write!(terminal, "{z}");
                                write!(terminal, " ");
                            }
                            Difference::Add(ref z) => {
                                terminal.fg(term::color::WHITE).unwrap();
                                terminal.bg(term::color::GREEN).unwrap();
                                write!(terminal, "{z}");
                                terminal.reset().unwrap();
                                write!(terminal, " ");
                            }
                            Difference::Rem(_) => (),
                        }
                    }
                    writeln!(terminal);
                } else {
                    terminal.fg(term::color::BRIGHT_GREEN).unwrap();
                    writeln!(terminal, "+{x}");
                };
            }
            Difference::Rem(x) => {
                terminal.fg(term::color::RED).unwrap();
                writeln!(terminal, "-{x}");
            }
        }
    }
    terminal.reset().unwrap();
    terminal.flush().unwrap();
}
