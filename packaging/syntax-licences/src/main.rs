//! Prints the licences of the syntax definitions compiled into spud, for the release workflow to
//! append to THIRD-PARTY-LICENSES.txt. spud's code viewer takes them from the two-face crate, which
//! collects them from the bat project, each under its own licence; cargo-about can't list them, as
//! they aren't crates. This program shares spud's lockfile, so it lists the two-face spud is built with.

const RULE: &str =
    "================================================================================";
const THIN_RULE: &str =
    "--------------------------------------------------------------------------------";

fn main() {
    println!("\n{RULE}\nSyntax definitions\n");
    println!(
        "The code viewer colours text with syntax definitions from the bat project, by way of"
    );
    println!("the two-face crate. Each is under the licence below its path.");
    for licence in two_face::acknowledgement::listing().for_syntaxes() {
        println!(
            "\n{THIN_RULE}\n{}\n\n{}",
            licence.rel_path.display(),
            licence.text.trim_end()
        );
    }
}
