# Validação do Clodagy 0.47.1

Em 12 de dezembro de 2026, os testes de carga, recuperação e regressão foram executados em Linux x86-64 com projetos descartáveis, CLIs simuladas e tela virtual Xvfb. Nenhuma tarefa real do GALES foi executada. Os resultados não medem o desempenho de provedores, o uso de cota ou a economia real de tokens.

**O ensaio de duas horas segue inconclusivo na versão corrigida.** A maior execução contínua durou 1 h 33 min 34 s. Em uma tentativa diferente, o Painel não chegou ao quadro esperado em três segundos. A causa permanece em aberto.

## Agendamentos em segundo plano

Na [versão 0.47.0](VALIDACAO-0.47.0.md), cada rodada criava conversas e mantinha as CLIs conectadas após o trabalho terminar. A correção acompanha as conversas iniciadas pelo agendamento e libera as conexões ociosas em segundo plano. Uma conversa aberta em uma aba ou no Mosaico, com trabalho pendente ou aguardando decisão, conserva a conexão. Veja o [guia de agendamentos](../README.md#agendamentos).

Com a janela oculta, cada rodada executou duas etapas. As amostras foram coletadas cerca de quatro segundos após a conclusão de cada rodada.

| Versão | Rodadas concluídas | Turnos acumulados | CLIs ainda abertas | Descritores do aplicativo | Threads |
| --- | ---: | ---: | ---: | ---: | ---: |
| 0.47.0 | 1 | 2 | 2 | 28 | 15 |
| 0.47.0 | 2 | 4 | 4 | 36 | 17 |
| 0.47.0 | 3 | 6 | 6 | 44 | 19 |
| 0.47.1 | 1 | 2 | 0 | 20 | 13 |
| 0.47.1 | 2 | 4 | 0 | 20 | 13 |
| 0.47.1 | 3 | 6 | 0 | 20 | 13 |
| 0.47.1 | 15 | 30 | 0 | 20 | 13 |

O teste com intervalo de um minuto conferiu todas as 15 rodadas, os 12 recibos mais recentes e os históricos dos 30 turnos, inclusive após a rotação dos recibos. O roteiro registrou sucesso antes de o terminal receber `SIGTERM`. Testes separados verificaram a recuperação das respostas e dos identificadores de sessão após reabrir o aplicativo, a manutenção de uma aba aberta e os bloqueios de autorização.

## Quatro agentes simultâneos

Cada rodada usou quatro projetos distintos, com dois simuladores do protocolo do Codex e dois de ACP. Os oito enviaram respostas parciais e concluíram os turnos. A CPU abaixo usa 100% para um núcleo lógico. O RSS inclui páginas compartilhadas e pode variar com a paginação do sistema.

| Fase | Duração | CPU média do Clodagy | CPU média das CLIs | Pico de RSS do Clodagy |
| --- | ---: | ---: | ---: | ---: |
| Primeira rodada | 90,8 s | 36,76% | 0,48% | 144,1 MiB |
| Repouso | 45,5 s | 0,00% | 0,00% | 145,2 MiB |
| Segunda rodada | 90,2 s | 36,27% | 0,43% | 145,8 MiB |
| Repouso | 45,7 s | 0,00% | 0,00% | 145,8 MiB |

As oito abas interativas permaneceram conectadas para a próxima mensagem. Fechar quatro liberou quatro CLIs e seus quatro auxiliares, preservou as conversas e reduziu os descritores de 52 para 36. Ao sair normalmente, o aplicativo encerrou os demais processos monitorados.

## Falhas, recuperação e prévia Git

- O teste cancelou pela interface uma CLI simulada que se suspendeu com `SIGSTOP`. Também cobriu erro e interrupção durante execuções simultâneas em projetos distintos.
- Após encerramento forçado com `SIGKILL` durante uma equipe ativa, os seis processos monitorados saíram. Duas reaberturas preservaram as três tarefas e os dois turnos sem novo envio.
- Foram verificados a reconexão a um terminal persistente com tmux, a recuperação de um arquivo inválido, o limite da fila e a retomada seletiva de etapas.
- A prévia de integração Git podia ficar cortada após a leitura assíncrona do diff. A janela agora mostra a autorização sem exigir movimento do mouse ou uma tecla extra. Duas passagens pelos cenários de sucesso, conflito e falha de checkpoint verificaram que a branch só avançou após autorização e que falhas bloquearam os dependentes.

![Prévia de integração com a autorização visível abaixo do diff](chat/rotinas/previa-integracao.png)

## Navegação prolongada

A base sintética continha 24 projetos, 720 tarefas e 17.280 mensagens. O roteiro alternou entre Tarefas, Painel e Relatórios, verificando a imagem de cada tela. Os tempos vão até a última amostra de cada processo e incluem 20 segundos de repouso inicial.

| Versão | Tempo observado | Trocas confirmadas | Motivo do fim da medição |
| --- | ---: | ---: | --- |
| 0.47.0 | 2 h 00 min 08 s | 11.053 | SIGTERM antes do repouso final |
| 0.47.1 | 1 h 33 min 34 s | 8.602 | SIGTERM |
| 0.47.1 | 14 min 36 s | 1.333 | SIGTERM |
| 0.47.1 | 11 min 16 s | 1.024 | Limite de três segundos ao abrir o Painel |
| 0.47.1 | 44 min 06 s | 4.055 | SIGTERM |

A origem dos sinais de encerramento dos terminais não foi determinada. Na maior execução da 0.47.1, o aplicativo manteve 17 descritores e 14 threads. Na repetição de 44 minutos, sem reenviar comandos, a mediana foi de 108,54 ms, o percentil 95 foi de 123,03 ms e o máximo foi de 357,30 ms. O atraso acima de três segundos não se repetiu. Essas medições incluem o envio do comando e a detecção do quadro no Xvfb.

Uma execução curta concluiu as duas pausas de 10 segundos e 120 segundos de navegação. Foram 185 trocas, com mediana de 73,75 ms e percentil 95 de 121,67 ms. O RSS terminou as duas pausas em 154,1 MiB. Para aprovar o teste prolongado, ainda é preciso completar 7.200 segundos de navegação e as duas pausas no mesmo processo da versão corrigida.

## Reproduzir as verificações

Os testes usaram Linux com Rust, Git, tmux, Xvfb, xauth, xdotool, Python 3.11, Pillow, libseccomp e renderização por software. Use um perfil de teste isolado para os testes de integração do Rust, inclusive os de memória local e tmux. Os roteiros gráficos abaixo criam seus próprios dados temporários.

```bash
cargo fmt --check
cargo clippy --release --locked --all-targets -- -D warnings
cargo test --release --locked -- --include-ignored
cargo build --release --locked
export LIBGL_ALWAYS_SOFTWARE=1
python3 scripts/validate_schedules.py
python3 scripts/validate_schedules.py --keep-open
python3 scripts/validate_schedules.py --protections
python3 scripts/validate_schedules.py --recurring
python3 scripts/validate_team_integration.py
xvfb-run -a -s '-screen 0 1500x1000x24 -nolisten tcp' python3 scripts/validate_concurrency.py --case stalled
xvfb-run -a -s '-screen 0 1500x950x24 -nolisten tcp' python3 scripts/validate_crash.py
LP_NUM_THREADS=2 xvfb-run -a -s '-screen 0 1500x1000x24 -nolisten tcp' python3 scripts/measure_concurrency.py --binary target/release/clodagy --active 90 --idle 45 --output /tmp/clodagy-carga
LP_NUM_THREADS=4 xvfb-run -a -s '-screen 0 1500x1000x24 -nolisten tcp' python3 scripts/measure_stability.py --seconds 7200 --idle-seconds 20 --out /tmp/clodagy-estabilidade.json
```

Passaram os 408 testes Rust, sendo 402 da aplicação e 6 externos. O SHA-256 do executável Linux x86-64 validado é `c2d957cc19f80af983a0e36c95ddc90e607a579986bdb9a36a940197dc1b4bfe`. Os hashes dos pacotes ficam em `dist/SHA256SUMS`.
