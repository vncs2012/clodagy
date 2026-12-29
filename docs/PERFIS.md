# Ferramentas e perfis na versão 0.2.0

Abra um projeto e selecione o cartão da ferramenta. A lista de perfis mostra exatamente qual comando ou diretório será usado. **Nova sessão** inicia essa escolha no projeto atual. Enquanto houver abas, os seletores ficam na barra acima dos terminais.

| Origem | O que aparece |
| --- | --- |
| Instalação principal | Claude Code, Codex CLI, Antigravity CLI (`agy`), OpenCode, [Grok Build](GROK-BUILD.md) e cadastros manuais que passaram pela verificação local. |
| Comando local nomeado | Executáveis com o padrão `ferramenta-nome` nos diretórios pesquisados. Por exemplo, `claude-empresa` e `claude-estagiario`. O primeiro executável válido na ordem do PATH tem precedência. A descoberta verifica o arquivo e suas permissões. O comando é iniciado quando o usuário pede uma sessão. |
| Perfil do Codex | Para versões cuja ajuda anuncia `--profile`, o Clodagy identifica o formato indicado pela CLI. A versão 0.172.0 usa arquivos `$CODEX_HOME/<nome>.config.toml`. Para o formato anterior, o aplicativo lê os nomes das tabelas em `[profiles]` no config.toml. A execução passa `--profile` e o nome como argumentos separados. |
| Diretório de configuração | Uma pasta `~/.claude-<nome>` com settings.json ou `~/.codex-<nome>` com config.toml também pode identificar um perfil. O processo recebe respectivamente `CLAUDE_CONFIG_DIR` ou `CODEX_HOME`. Um comando local com o mesmo nome tem prioridade, preservando o comportamento do lançador do usuário. |
| Cadastro manual | **Agentes locais** aceita um executável e argumentos. Um cadastro que aponta para uma CLI conhecida pelo nome principal aparece na família correspondente. Também é possível cadastrar outras ferramentas. |

“Perfil” identifica uma forma local de iniciar a ferramenta. A autenticação continua sob controle da CLI. Aliases e funções definidos apenas dentro de um shell precisam ser representados por um executável local ou por um cadastro equivalente com argumentos. Para o Antigravity, o comando documentado pelo Google é `agy`. [Guia oficial do Antigravity CLI](https://antigravity.google/docs/cli/tutorial/)

## Validação

- Na sessão gráfica de desenvolvimento, a prévia apresentou quatro ferramentas e seis perfis. Os três comandos do Claude foram encontrados no diretório de executáveis do usuário, e o Antigravity respondeu como versão 1.5.20. A verificação do Antigravity cobriu descoberta e versão.
- O teste gráfico de perfis usou programas locais em um HOME temporário. Confirmou os argumentos e o diretório de trabalho do lançador nomeado, a passagem de `CLAUDE_CONFIG_DIR` ao processo, a execução com `codex --profile equipe` e a preservação da identidade do perfil após reabrir. O lançador nomeado registrou exatamente uma execução, solicitada pela criação da sessão.
- Os sete testes Rust passaram, assim como Clippy com avisos tratados como erros. Os ensaios gráficos de terminal, clipboard, projetos, arraste de abas, tema claro, encerramento de descendentes e restauração passaram com a build release. Os menus iniciais de Codex e Claude foram abertos em paralelo, sem enviar tarefas.
- No ensaio Linux com X11 virtual e renderização por software, o aplicativo usou 60,77 MiB de PSS sem sessões e 69,18 MiB com quatro terminais de teste em repouso. Ambos os intervalos registraram zero ticks de CPU do aplicativo. Na rajada de 14.942.208 bytes, a CPU média do aplicativo foi de 114,66% de um núcleo. [Resultados separados por aplicativo e CLIs](medicoes-0.2.0.json)

Para repetir o teste específico de perfis no checkout:

```sh
cargo test --release --locked
cargo build --release --locked
LIBGL_ALWAYS_SOFTWARE=1 LP_NUM_THREADS=2 xvfb-run -a -s '-screen 0 1360x850x24' \
  /usr/bin/python3 scripts/validate_linux.py --profiles-only --out /tmp/clodagy-perfis
```
