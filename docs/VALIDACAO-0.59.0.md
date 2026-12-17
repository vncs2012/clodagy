# Clodagy 0.59.0 · Estabilidade e desempenho

Validação de 15 de dezembro de 2026 em Linux x86-64. A versão reduz gravações em **Tarefas**, protege a cópia de segurança durante o uso e torna a montagem do painel móvel mais econômica. Os comandos e a disposição dos controles continuam os mesmos.

## O que foi medido

O perfil de navegação continha 24 projetos, 720 tarefas, 17.280 mensagens e 8.640 registros de uso. Os dois executáveis rodaram com renderização por software, duas threads de renderização e janela de 1.130 × 740 no Xvfb. Os perfis e os dados eram temporários.

| Ensaio | 0.58.0 | 0.59.0 |
|---|---:|---:|
| Substituições de `workspace.json` em 12 cliques sem alteração | 12 | 0 |
| Bytes escritos pelo processo nesses cliques | 134.336.884 | 12.724 |
| CPU do processo nesses cliques | 1.470 ms | 1.220 ms |
| Aba e rascunho recuperados após encerrar e reabrir | Sim | Sim |
| Medianas de resposta HTTP móvel, duas rodadas | 10,19 e 9,36 ms | 7,87 e 7,98 ms |
| Percentil 95 de resposta HTTP móvel | 11,56 e 10,81 ms | 9,36 e 9,21 ms |
| Mediana de navegação no computador, 93 transições em 60 s | 75,98 ms | 79,02 ms |
| Percentil 95 de navegação no computador | 114,22 ms | 117,95 ms |
| CPU durante a navegação, em relação a um núcleo | 19,00% | 20,17% |
| CPU em repouso antes e depois da navegação | 0% | 0% |

Em **Tarefas**, o Clodagy compara a disposição atual com a última enviada para gravação. A comparação considera o projeto, a ordem das abas, a seleção, o foco e as proporções das divisórias. Ela dispensa copiar todo o histórico a cada clique. O teste observa as substituições do arquivo de 11.193.743 bytes e o contador `wchar` de `/proc`, que inclui outras escritas do processo. Esse contador não mede bytes físicos no disco. Uma segunda rodada confirmou o mesmo número de substituições e a restauração do foco e da divisória após um arraste entre duas conversas.

No celular, o aplicativo reaproveita dados já montados, busca o detalhe pelo identificador e seleciona os 64 resumos prioritários antes da ordenação final. As medições incluem a chamada HTTP em loopback e a leitura da resposta JSON. Foram cinco consultas de aquecimento e 100 cronometradas por rodada, com 720 tarefas, 128 salas, 64 resumos e 60 mensagens de 16.000 bytes. A ordem foi 0.58, 0.59, 0.59 e 0.58. Os testes verificaram também a quantidade de mensagens, a sala solicitada e a ocultação de dados privados.

A navegação entre **Tarefas**, **Painel** e **Relatórios** ficou ligeiramente mais lenta na comparação curta. Foi uma rodada por versão, com verificação dos quadros a intervalos de 35 ms. Essa amostra é insuficiente para atribuir a variação a uma causa específica.

Em uma execução adicional de cinco minutos, a 0.59.0 completou 462 transições sem falha de tela. Manteve 17 descritores, 10 threads e 156,6 MiB de memória residente durante a navegação. A mediana ficou em 104,81 ms e o percentil 95 em 115,30 ms. Outros ensaios gráficos rodaram em paralelo. A memória proporcional (PSS) variou entre 71,69 e 104,28 MiB durante a navegação, com bibliotecas compartilhadas por vários processos. O ensaio não mede estabilidade por horas ou dias.

A ferramenta grava um resumo parcial na mudança de fase e a cada 30 segundos de amostragem. O teste de interrupção por `SIGTERM` preservou quatro transições e quatro amostras com estado `interrupted`. Uma interrupção abrupta pode deixar o último resumo em `running`.

[Resumo numérico das medições](chat/estabilidade/medicoes-0.59.0.json)

## Recuperação e concorrência

- O ensaio encerrou o aplicativo com `SIGKILL` durante um turno, reabriu o histórico e verificou que a mensagem não foi reenviada. Em seguida, danificou o arquivo principal, restaurou o backup, danificou o principal novamente com a janela aberta e digitou um rascunho. A 0.58.0 substituiu o backup válido por dados inválidos. Na 0.59.0, a cópia permaneceu idêntica byte a byte e serviu para uma nova restauração. O backup representa o estado anterior e pode não incluir a última edição.
- Os testes Rust cobriram a remoção do principal em uso, uma escrita bloqueada seguida de nova tentativa, duas gravações com confirmação e o fechamento com gravações pendentes. A recuperação foi simulada no sistema de arquivos, sem corte de energia.
- Em dois projetos, quatro subprocessos simulados trabalharam ao mesmo tempo. A falha de um deles, a interrupção manual e o cancelamento de uma CLI travada mantiveram as outras tarefas independentes. O teste de carga executou duas rodadas de quatro conversas por 15 segundos de atividade cada, fechou quatro abas e verificou a saída dos processos restantes ao encerrar. A reconexão ao terminal persistente preservou o processo e a entrada.
- A fila de validações passou nas configurações sequencial e paralela. Os agendamentos bloquearam disparos diante de uma pasta substituída ou uma falha de gravação. Reinício, pausa e execução em segundo plano preservaram o histórico.

## Codex e Claude instalados

O teste executou **Codex CLI 0.177.1** e **Claude Code 2.1.339** com perfis descartáveis, credenciais fictícias distintas e um servidor HTTP local. A rede do teste tinha somente a interface de loopback. O servidor recebeu um pedido de cada CLI antes de liberar as respostas. O Claude concluiu primeiro e cada projeto recebeu apenas a própria mensagem.

[Dois turnos em andamento](chat/estabilidade/clis-simultaneas.png) · [Apenas o Codex em andamento](chat/estabilidade/clis-em-andamento.png) · [Resultado dos dois turnos](chat/estabilidade/clis-concluidas.png)

## Verificação da versão

Passaram 543 testes Rust, incluindo os normalmente ignorados, a formatação, o Clippy em desenvolvimento e produção com avisos tratados como erros e o Ruff nos scripts alterados. A interface foi exercitada com as bibliotecas do Ubuntu 22.04. O maior símbolo de glibc exigido pelo executável é 2.35.

Os 53 cenários distintos de interface de Equipes incluíram continuação de conversa, imagens e área de transferência, modelo e esforço, revisão de código, delegação, autonomia, quadro, histórico, mensagens entre salas e troca de arquivos com SSH simulado. Três testes gráficos expiraram na primeira execução paralela. Depois que passaram a aguardar os botões estabilizarem, a remoção de destino, a aplicação do patch e a preservação de edições em conflito passaram com o mesmo executável.

O painel móvel foi testado no Chromium com servidor local, incluindo convidados, revogação de acesso, supervisão e opções de execução. O ensaio do Telegram usou uma compilação separada com transporte simulado. Não houve uso de contas reais, envio externo, acesso a um host SSH real ou teste em aparelho físico.

SHA-256 do executável de produção

`08eb1dd420635150979a830b2eb9236c084caea46a510e783bdbaf3442840b04`

## Reprodução no código-fonte

Use a compilação de produção e os [comandos de concorrência e estabilidade](../README.md#concorrência-e-estabilidade). Para comparar gravações com a 0.58.0, informe `--binary` com o caminho da versão anterior e acrescente `--baseline` apenas a esse ensaio. Os demais testes abaixo usam Linux, Xvfb, xdotool e Python com Pillow. A suíte completa também requer tmux.

```sh
cargo test --locked -- --include-ignored --test-threads=3
cargo fmt --all -- --check
cargo clippy --locked --all-targets -- -D warnings
cargo clippy --locked --release --all-targets -- -D warnings
xvfb-run -a -s '-screen 0 1500x1000x24 -nolisten tcp' python3 -B scripts/validate_crash.py
xvfb-run -a -s '-screen 0 1500x1000x24 -nolisten tcp' python3 -B scripts/validate_recovery.py
xvfb-run -a -s '-screen 0 1500x1000x24 -nolisten tcp' python3 -B scripts/validate_persistence.py
xvfb-run -a -s '-screen 0 1500x1000x24 -nolisten tcp' python3 -B scripts/measure_concurrency.py --binary target/release/clodagy --output /tmp/clodagy-carga --active 15 --idle 5 --sample 1
```
