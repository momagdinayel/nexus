// The program's own sentences that reach the screen (reasons, notes, errors). They are written in
// English by the core, so the interface translates them here. Two kinds:
//   STATIC   : the sentence is always exactly this text
//   PATTERNS : the sentence has a value in it (a number, a name); the pattern pulls the value out
// Anything not listed is shown exactly as it came, never hidden and never guessed at.
//
// `N_` only marks a string so the translation check can find it; it returns the text unchanged.
const N_ = (s: string): string => s;

export const STATIC: string[] = [
  // backup check
  N_("Not under Git and not in a synced folder: no other copy was found."),
  N_("No Git remote and not in a synced folder."),
  N_("Has Git history but no remote and is not in a synced folder: it exists only on this computer."),
  N_("The current branch has no upstream, so there is nothing to compare it with."),
  N_("Pushed, and nothing uncommitted."),
  // git check
  N_("git took too long to answer (is this folder on a slow or disconnected drive?)."),
  N_("This folder is not a git repository, so there is nothing to check."),
  N_("Not checked: this repository's settings make git run other programs, so NEXUS will not ask it for its status. Check it yourself in a terminal."),
  N_("A repository in your home folder: git would track everything in your account."),
  N_("A repository in a folder that usually holds unrelated files."),
  N_("That app is not installed on this Mac."),
  N_("The app could not be opened."),
  // secret names and kinds
  N_("environment file"), N_("auth.json file"), N_("VPN config"), N_("vault tooling file"), N_("private key / certificate extension"),
  N_("key file extension"), N_("key store extension"), N_("VPN config extension"),
  N_("AWS access key"), N_("GitHub token"), N_("Slack token"), N_("Google API key"), N_("JSON web token"), N_("API secret key"),
  N_("authorization header"), N_("password in a web address"), N_("password or token assignment"), N_("private key"),
  // compare
  N_("A file could not be read. It may have been moved or deleted."), N_("Only files can be compared."), N_("A file could not be opened."),
  N_("The two files are identical."), N_("The files differ. They are binary, not plain text, or too large to show line by line."),
  // rule packs and starter rules
  N_("Old installers"), N_("Installers (.dmg, .pkg, .exe, .msi) in Downloads that are two weeks old or more."),
  N_("Old screenshots"), N_("Screenshots on the Desktop that are a month old or more."),
  N_("API collections"), N_("Postman and Apidog exports lying in Downloads."),
  N_("Documents in Downloads"), N_("PDF, Word, Excel and PowerPoint files in Downloads that are a month old or more."),
  N_("Big files"), N_("Anything of 500 MB or more in Downloads that is two weeks old or more."),
  // command errors
  N_("That folder is not a project from the last scan. Scan again, then retry."), N_("Scan some folders first."),
  N_("Another check is still running. Wait for it to finish."), N_("Choose at least one folder to scan."), N_("A scan is already running."),
  N_("A scan is running. Wait for it to finish."), N_("Nothing valid to move."), N_("That is not a path NEXUS can show."), N_("File no longer exists."),
  N_("Nothing to move."), N_("That file is not from the last scan."), N_("That file no longer exists. It may have been moved or deleted."),
  N_("That folder is not pinned."), N_("That folder no longer exists. It may have been moved, renamed or unplugged."),
  N_("The first file is not from the last scan."), N_("The second file is not from the last scan."), N_("Unknown rule pack."),
  N_("The secret check stays off."), N_("The secret check is switched off. Turn it on first; it needs your confirmation."),
  N_("Choose both folders with the Choose buttons."), N_("That is not a folder NEXUS can show."), N_("That folder is not part of the last scan."),
  N_("That profile no longer exists."), N_("None of this profile's folders can be found right now (moved, renamed or not connected)."),
  N_("Unknown way of opening a project."), N_("That folder could not be found."), N_("Only folders can be pinned."),
  N_("Only folders can be protected."),
  N_("The list of protected folders could not be read, so nothing was done. Fix or remove protected.json in NEXUS's data folder."),
  N_("it is inside a protected folder, so it was left alone"),
  N_("the archived file is gone"),
  N_("what is there is no longer a plain file"),
  N_("its contents are not what they were when it was first checked"),
  N_("That is not a NEXUS settings file."),
  N_("That file is too big to be a NEXUS settings file."),
  N_("That settings file is from a version this NEXUS does not understand."),
  N_("That settings file has too many rules."),
  N_("Unknown report."),
  N_("Give the profile a name."), N_("Add at least one folder to the profile."),
  N_("These are the same folder. Choose the original and its copy."), N_("One folder is inside the other. Choose two separate folders."),
  N_("That file is not in that batch (it may already be restored)."),
  N_("a rule has no name"),
  N_("A scan is running."),
  N_("Unknown report."), N_("Unknown update channel."), N_("You already have the newest version."), N_("That version name is not one NEXUS can install."),
  N_("Could not check for updates. Are you online?"), N_("Could not check: the releases page is private or not reachable from here."),
];

/** [pattern, template with {name} holes, names of the groups in order] */
export const PATTERNS: [RegExp, string, string[]][] = [
  [/^A different version is now the newest \((.+)\)\. Check for updates again\.$/s, N_("A different version is now the newest ({tag}). Check for updates again."), ["tag"]],
  [/^Not a readable folder: (.+)$/s, N_("Not a readable folder: {p}"), ["p"]],
  [/^Not a folder: (.+)$/s, N_("Not a folder: {p}"), ["p"]],
  [/^Not under Git, but inside your (.+) folder, so a synced copy likely exists \(without history\)\.$/s, N_("Not under Git, but inside your {p} folder, so a synced copy likely exists (without history)."), ["p"]],
  [/^Has Git history but no remote; a synced copy likely exists in (.+)\.$/s, N_("Has Git history but no remote; a synced copy likely exists in {p}."), ["p"]],
  [/^(\d+) commits? not pushed to the remote\.$/, N_("{n} commit not pushed to the remote.|{n} commits not pushed to the remote."), ["n#"]],
  [/^(\d+) files? with uncommitted changes, last touched (\d+) days ago\.$/, N_("{n} file with uncommitted changes, last touched {d} days ago.|{n} files with uncommitted changes, last touched {d} days ago."), ["n#", "d"]],
  [/^(\d+) files? with uncommitted changes\.$/, N_("{n} file with uncommitted changes.|{n} files with uncommitted changes."), ["n#"]],
  [/^name contains '(.+)'$/s, N_("name contains ‘{w}’"), ["w"]],
  [/^Not shown: this file's name looks sensitive \((.+)\)\. Open it yourself if you need to compare it\.$/s, N_("Not shown: this file's name looks sensitive ({why}). Open it yourself if you need to compare it."), ["why#"]],
  [/^Fix the rule problems first: (.+)$/s, N_("Fix the rule problems first: {why}"), ["why#"]],
  [/^Could not save your pins: (.+)$/s, N_("Could not save your pins: {why}"), ["why"]],
  [/^Could not save the setting: (.+)$/s, N_("Could not save the setting: {why}"), ["why"]],
  [/^Could not save the profile: (.+)$/s, N_("Could not save the profile: {why}"), ["why"]],
  [/^Could not save the profiles: (.+)$/s, N_("Could not save the profiles: {why}"), ["why"]],
  [/^git could not read this repository: (.+)$/s, N_("git could not read this repository: {why}"), ["why"]],
  [/^The app could not be opened: (.+)$/s, N_("The app could not be opened: {why}"), ["why"]],
  [/^A profile can hold up to (\d+) folders\.$/, N_("A profile can hold up to {n} folders."), ["n"]],
  [/^You can keep up to (\d+) profiles\. Delete one first\.$/, N_("You can keep up to {n} profiles. Delete one first."), ["n"]],
  [/^You can pin up to (\d+) folders\. Remove one first\.$/, N_("You can pin up to {n} folders. Remove one first."), ["n"]],
  [/^rules file is not valid: (.+)$/s, N_("The rules file is not valid: {why}"), ["why"]],
  [/^cannot read rules file: (.+)$/s, N_("The rules file cannot be read: {why}"), ["why"]],
  [/^'(.+)': needs at least one condition \(extensions, name_contains, older_than_days or min_size_mb\)\. A rule that matches every file is not allowed\.$/s, N_("‘{rule}’: needs at least one condition (extensions, name_contains, older_than_days or min_size_mb). A rule that matches every file is not allowed."), ["rule"]],
  [/^'(.+)': extensions are written without a dot, like "pdf"$/s, N_("‘{rule}’: extensions are written without a dot, like “pdf”"), ["rule"]],
  [/^'(.+)': name_contains has an empty word$/s, N_("‘{rule}’: name_contains has an empty word"), ["rule"]],
  [/^'(.+)': watch and move_to are required$/s, N_("‘{rule}’: watch and move_to are required"), ["rule"]],
  [/^'(.+)': watch and move_to must be a full path \(or start with ~\/\)$/s, N_("‘{rule}’: watch and move_to must be a full path (or start with ~/)"), ["rule"]],
  [/^'(.+)': watch and move_to are the same folder$/s, N_("‘{rule}’: watch and move_to are the same folder"), ["rule"]],
  [/^'(.+)': folder not found: (.+)$/s, N_("‘{rule}’: folder not found: {p}"), ["rule", "p"]],
  [/^Watcher: (.+)$/s, N_("Watcher: {why}"), ["why#"]],
];
