# Clodagy 0.47.0 · Agendamentos, equipes portáteis e diagnóstico

As três funcionalidades usam recursos locais. Os testes de interface foram feitos com perfis descartáveis, telas virtuais X11 e respostas simuladas. Nenhuma tarefa real do GALES foi executada e os testes não medem economia de tokens de uma conta real.

## Agendamentos

![Execuções de uma equipe e de uma tarefa independente](chat/rotinas/agenda.png)

- A [criação de uma tarefa](chat/rotinas/criar.png) preservou o projeto selecionado, a mensagem e a frequência. Uma tarefa sem projeto só enviou a mensagem após confirmação e executou em uma pasta própria.
- A [autorização de uma equipe](chat/rotinas/autorizar.png) permitiu um disparo no horário com a janela oculta. Análise e Revisão terminaram em ordem no projeto Oficina, enquanto a interface continuou em Loja. O roteiro conferiu o registro em disco no instante da chamada à CLI e abriu a conversa pela data do histórico.
- Na [reabertura com horário vencido](chat/rotinas/reinicio.png), o aplicativo esperou uma decisão. Pular, pausar e retomar não fizeram envios. Os testes Rust também avaliaram recorrências, horário de verão e a leitura de configurações anteriores.
- A [substituição da pasta após autorizar](chat/rotinas/bloqueio.png) e uma falha simulada de gravação impediram o envio. O teste verificou o histórico e a ausência de turnos da CLI.

O [guia de agendamentos](../README.md#agendamentos) explica o comportamento com o aplicativo fechado, a renovação das autorizações e as restrições de pasta do Claude Code. A execução em segundo plano foi exercitada no X11. O teste não cobre suspensão prolongada do computador ou todas as variantes de Wayland.

## Compartilhar equipes

A [prévia de exportação](chat/rotinas/exportar.png) exige confirmação antes de escrever o arquivo. O teste verificou uma colisão de nome no disco e a recusa de uma versão do formato incompatível. A importação esperou o [mapeamento do perfil ausente](chat/rotinas/importar.png), criou uma [cópia numerada](chat/rotinas/equipe.png) e manteve o diagrama, as dependências, os parâmetros, as regras e os critérios após reiniciar. A importação não enviou instruções a agentes.

O [guia de compartilhamento](../README.md#compartilhar-equipes-por-arquivo) detalha o conteúdo do JSON. Os textos livres permanecem no arquivo e precisam de revisão antes de sair do computador.

## Central de diagnóstico

![Sessões, último resultado e atalhos para as tarefas](chat/rotinas/sessoes.png)

O teste de [perfis locais](chat/rotinas/perfis.png) alterou uma permissão em um executável simulado e verificou o resultado da nova consulta. A página identificou falha, interrupção e terminais persistentes ativos e encerrados. A navegação abriu a conversa correta em outro projeto. Também foram verificados o filtro de persistentes, a [rolagem em janela compacta](chat/rotinas/compacto.png) e o texto copiado. O relatório agrega as contagens sem os marcadores privados dos dados de teste. Veja o [guia de diagnóstico](../README.md#diagnóstico-das-clis-e-sessões).

## Reproduzir as verificações

No código-fonte, use Linux x86-64 com Rust, Git, tmux, Xvfb, xdotool, Python 3 e Pillow. O teste de agendamentos também aceita `--light`.

```bash
cargo test --release --locked -- --include-ignored
cargo clippy --release --locked --all-targets -- -D warnings
cargo build --release --locked
python3 scripts/validate_schedules.py --out /tmp/clodagy-agenda
python3 scripts/validate_schedules.py --protections --out /tmp/clodagy-bloqueios
python3 scripts/validate_team_exchange.py --theme both --out /tmp/clodagy-compartilhar
python3 scripts/validate_diagnostics.py --out /tmp/clodagy-diagnostico
```

Passaram 406 testes em Rust, com 400 testes da aplicação e 6 testes externos. A verificação incluiu também o editor visual, a importação de skills, a fila, a execução simultânea de agentes, o fluxo clássico, as worktrees e os checkpoints. O executável Linux x86-64 tem SHA-256 `76fc94ac8dcf1f854109abfdce0e83f8811b70a6723770f8612e01273cc7b134`. Os hashes dos arquivos de distribuição ficam em `dist/SHA256SUMS`.
