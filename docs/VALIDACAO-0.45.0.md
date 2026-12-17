# Clodagy 0.45.0 · Worktrees em equipe e checkpoints automáticos

A versão foi validada no Linux x86-64 usando Git local, projetos descartáveis e telas X11 virtuais. As CLIs de teste responderam com dados simulados. Nenhum prompt foi enviado aos provedores. A revisão de código e o parecer de QA dos exemplos servem para testar o fluxo.

## Uma versão para validar

![Duas etapas de implementação, QA e entrega concluídas](chat/protecao/fluxo.png)

No [preparo da rodada](chat/protecao/preparo.png), Cadastro A e Cadastro B receberam worktrees próprias a partir do mesmo commit. A pasta principal continha uma edição sem commit e um arquivo novo. As duas etapas iniciaram em paralelo. Cada CLI simulada conferiu o conteúdo do checkpoint antes de escrever.

| Ensaio | Resultado verificado |
|---|---|
| Integração das edições | A e B alteraram arquivos diferentes sem fazer commit. QA e Entrega leram as duas mudanças na mesma terceira worktree, sem receber os arquivos locais da pasta principal. |
| [Revisão no destino](chat/protecao/integracao.png) | Após verificar que a pasta principal estava preservada, o teste desfez nela apenas as alterações de preparação. Clicar no botão desabilitado manteve a branch intacta. Depois da autorização, o Git avançou exatamente até o commit aprovado. As duas worktrees de origem mantiveram as edições e os commits originais. |
| [Conflito](chat/protecao/conflito.png) | As duas implementações alteraram o mesmo trecho. A combinação foi interrompida, sem iniciar QA ou Entrega. O teste conferiu a pasta principal e as origens. |
| [Falha ao criar o checkpoint](chat/protecao/bloqueio.png) | O teste obstruiu o diretório de gravação de A. Apenas B executou. QA e Entrega ficaram bloqueadas. |
| Modo manual | Os quatro cenários de paralelismo anterior passaram, incluindo a convergência bloqueada quando **Integrar dependências** fica desmarcado. |

Os testes em Rust cobriram também a identidade das pastas, alterações no índice, arquivos adicionados ao Git, subpastas, invalidação da versão aprovada, bloqueio de configurações incompatíveis e preservação das origens em caso de conflito. Há cobertura de roteamento para três origens e dependências indiretas. O ensaio gráfico combinou duas origens.

## Restaurar a edição que já existia

![Prévia da restauração do conteúdo anterior à execução](chat/protecao/restaurar.png)

Em um projeto com alterações locais, a etapa Implementação recebeu uma cópia automática vinculada à subtarefa. O teste abriu **Ver checkpoint** e conferiu que o clique antes da confirmação preservava a edição do agente. Após confirmar, os bytes anteriores foram restaurados e a cópia de segurança guardou a edição do agente. O commit e o arquivo não rastreado foram preservados. Em outra rodada, [desmarcar a etapa](chat/protecao/checkpoints.png) permitiu executar sem criar a cópia.

Os checkpoints cobrem arquivos rastreados, até 64 MiB. Restauração exige a mesma pasta, branch, versão e índice. Consulte o [guia de checkpoints](../README.md#checkpoints-e-integração-local) e o [guia de integração](../README.md#integrar-dependências) antes de repetir uma rodada.

## Verificações técnicas

- Os testes Rust passaram com 362 testes da aplicação e 6 testes externos. O Clippy passou com avisos tratados como erro. A formatação e o Ruff dos novos scripts passaram.
- A validação de regressão incluiu chat, projetos sem Git, receitas, retomadas, correções, filas, limites de consumo, paralelismo, memória e conhecimento por etapa. A interface também iniciou com o ambiente gráfico e a glibc 2.35 do Ubuntu 22.04.
- O executável testado tem SHA-256 `993641d1f99d2c2dc4ee0b4afca6a3377bd531ac0c3ffca1715c2dd81eb9ba46`. Os hashes dos pacotes ficam em `dist/SHA256SUMS`.

Para repetir os cenários novos, compile em modo release e use um ambiente Linux com Git que suporte `merge-tree --write-tree`, Xvfb, xdotool, Python 3 e Pillow. Os scripts criam perfis temporários e iniciam o próprio servidor gráfico.

```bash
cargo test --release --locked -- --include-ignored
cargo build --release --locked
python3 scripts/validate_team_integration.py --out /tmp/clodagy-integracao
python3 scripts/validate_team_checkpoints.py --out /tmp/clodagy-checkpoints
python3 scripts/validate_parallelism.py --out /tmp/clodagy-paralelismo
```
