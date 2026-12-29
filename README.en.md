# Clodagy for Linux

Keep a conversation, terminal and Git diff together for each coding task. Clodagy is a Rust desktop app with a Brazilian Portuguese interface. Work in an existing checkout or create a Git worktree for an isolated change.

[Releases](https://github.com/vncs2012/clodagy/releases) · [Português](README.md) · [Validation record 0.65.0 (Portuguese)](docs/VALIDACAO-0.65.0.md) · [License](LICENSE.md) · [Contribute](CONTRIBUTING.md)

![Clodagy showing a simulated request for permission in the approved conversation layout](docs/layout-2027/trilha/permissao.png)

## Try a task

1. Install a Linux x86-64 package from Releases. For changes that have not shipped yet, build the current checkout with Rust 1.93.1 and `cargo build --locked`, then start `target/debug/clodagy`. See the [Linux build notes](README.md#desenvolvimento-e-distribuição).
2. Install and authenticate a supported CLI separately. The source tree supports Claude Code, Codex CLI, Antigravity CLI, OpenCode and Grok Build. The app uses the local CLI's credentials and permissions. Provider charges may apply.
3. Choose **Projetos** (projects), open a disposable checkout and select **Nova tarefa** (new task). Select your agent and **Iniciar conversa** (start chat) or **Abrir terminal** (open terminal).
4. Ask the agent to explain the project's test command before changing files. Review any tool request, then inspect **Alterações** (changes). Check the active directory before approving a command.

## Install a released version

This branch previews 0.65.0. Build this checkout to try the updated Teams workspace. For a published build, use the version number of the downloaded package in the examples below.

Download the package and `SHA256SUMS` from the same release and check the files.

```sh
sha256sum -c --ignore-missing SHA256SUMS
```

On Ubuntu, install the Debian package with `sudo apt install ./clodagy_0.65.0_amd64.deb`. To run the portable version, extract `clodagy-0.65.0-linux-x86_64.tar.gz` and start `./clodagy-0.65.0-linux-x86_64/clodagy`. See the [Portuguese installation guide](docs/INSTALACAO.md).

## Desktop notification privacy

Open **Preferências → Privacidade** and enable **Ocultar nomes nos avisos do Linux** to hide task, team, card, and project names in future desktop notifications. The notification type and open action remain visible. New profiles enable the option by default; existing profiles start with it disabled to preserve their previous behavior. The setting applies only to new Linux desktop notifications.

New profile directories are private to the user. A normal save replaces the previous backup. Numbered recovery files stay on disk until you remove them. Close Clodagy and verify that your data was recovered before deleting those files. Existing directories and files that are not replaced retain their permissions.

## Grok Build in this source tree

Run `grok login` from your shell. Clodagy checks the CLI's command list and starts `grok agent stdio` for chat. A compatible CLI can offer model selection and session loading. Run `grok agent --help` if you only see terminal mode. The Grok desktop app alone does not provide this integration. [Protocol and test notes](docs/GROK-BUILD.md)

The local test uses a simulated agent. With the dependencies in [Linux CI](.github/workflows/linux.yml), run:

```sh
cargo build --locked
LIBGL_ALWAYS_SOFTWARE=1 xvfb-run -a -s '-screen 0 1500x950x24' \
  /usr/bin/python3 scripts/validate_opencode.py --cli grok --binary target/debug/clodagy
```

## Try a reusable team

Import [Bugnaldo](examples/teams/bugnaldo.json) via **Equipes → Compartilhar… → Importar JSON**. Map each role to an available team profile. Triage precedes approval for implementation. Testing and functional QA feed a final review. This example does not require a specific issue tracker. Grok Build is currently intended for interactive tasks.

## Help improve Clodagy

Try the [first-run checklist](https://github.com/vncs2012/clodagy/issues/1) or report a [CLI compatibility result](.github/ISSUE_TEMPLATE/cli.md). Include the app version, Linux distribution, CLI version and expected behavior. Omit access tokens, private repository names and raw conversation logs.
