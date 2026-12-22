# Security

## Reporting

Report a harmful mod, a stolen account or a weakness of this registry in private: on GitHub, open
the tab **Security** and choose **Report a vulnerability**. Please do not open a public issue before
players are protected.

Tell us the id and version of the mod, what it does, and how you noticed.

## What we do

- A harmful version gets an advisory. Patchbay then refuses to start it, also where it is installed.
- We say publicly what happened and what players should do.

## What the registry promises

- What you install is exactly what was submitted: every file has a hash, and the list is signed.
- Published versions never change.
- A program checked every version: it opens no files of the player, starts no programs and reaches nothing else
  on the PC. It can only use the internet for the sites it lists. "Reviewed" means that a person has read it, too.

It does not promise that a mod is good. It can crash the game or change what is in it, and tell its sites what
happens there. If you find a way
out of the sandbox, please report it as above: every mod could use it.

## The signing key

The key exists offline and as a secret of the environment `registry`, which only the branch `main`
can use. Workflows for pull requests never see it. If it leaks, we make a new one, and Patchbay needs
an update or a new setting to accept it.
