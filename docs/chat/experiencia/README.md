# Chat e equipe no Clodagy 0.8.0

## O que mudou na janela

Na demonstração da versão anterior, dez linhas de execução separavam o pedido do resultado. Os marcadores Markdown apareciam literalmente. Para entender uma delegação, o menu mostrava apenas o nome e o estado. A pasta, a memória e as ações disputavam a primeira linha com a conversa.

A aba identifica a tarefa. O compositor mostra o perfil de destino, o nome da tarefa e a skill escolhida. O primeiro envio inicia a CLI local na pasta do projeto. Durante o turno, o campo guarda um rascunho até o próximo envio manual. Cada conversa mantém o seu enquanto a janela estiver aberta.

**Equipe**, no canto superior direito, mostra o agente principal e a árvore de delegações que a CLI comunicou. Expanda um nome para consultar o responsável, a função e o pedido, quando fornecidos, a última atividade, o tempo observado pelo Clodagy e o trecho de resultado recebido. **Atenção** reúne decisões, falhas e estados desatualizados. **Resultados** reúne respostas disponíveis e conclusões informadas. A filiação registra quem delegou o trabalho. A espera pelo subagente aparece quando o Codex anuncia a operação de espera.

Os pedidos de aprovação permanecem junto ao campo de mensagem durante a rolagem. **Ver pedido completo** abre o alvo e os parâmetros informados antes de permitir uma vez ou recusar. Ao interromper a tarefa, o diálogo informa o perfil e o alcance do encerramento. As mensagens já recebidas ficam no histórico. Uma nova instrução depende de envio manual.

Os comandos se agrupam em blocos expansíveis entre as mensagens. **Copiar** leva o Markdown da resposta à área de transferência. O texto acompanha a largura da janela, e tabelas ou blocos de código largos têm rolagem lateral. Ao subir na conversa, **Ir para a última mensagem** volta ao fim. Em janelas compactas, **Projetos e tarefas** e **Equipe** abrem painéis sobre a conversa. **Escape** fecha o painel.

## Ensaio real

Em 1 de dezembro de 2026, o Codex CLI local 0.172.0 executou a skill de projeto `analisar-pss` em uma pasta temporária contendo os dois relatórios de PSS do Clodagy. O agente delegou a leitura de um JSON a `/root/chat` e a do outro a `/root/terminal`. A janela registrou os dois em execução simultânea, a espera do agente principal e, ao final, os resultados individuais e a tabela conjunta. A cópia integral pelo botão do chat foi comparada com a resposta salva.

![Dois subagentes reais trabalhando, com o agente principal aguardando](delegacao.png)

A resposta conferiu com os totais registrados nos arquivos, **1.711,69 MiB** para dois chats Codex e **100,24 MiB** para a rajada em quatro terminais. Esses números são o conteúdo dos relatórios analisados pela tarefa. [Resultado no chat](resultado.png) · [Detalhe do subagente](resultado-subagente.png) · [Histórico real reaberto em 560 × 640](janela-compacta.png)

## Ciclo de vida e compatibilidade

Rust 1.93.1, egui/eframe 0.31.1 e egui_dock 0.16.0 continuam responsáveis pela janela e pelos painéis. O renderizador nativo egui_commonmark 0.20.0 usa a mesma versão do egui. O parser pulldown-cmark 0.12.2 identifica os blocos que precisam de rolagem horizontal própria. Cargo.lock fixa a resolução. Os recursos de busca remota de imagens permanecem desativados.

Os adaptadores traduzem eventos públicos da CLI. O chat e o inspetor consomem os mesmos eventos por tarefa, independentemente da aba ou painel. A interface carrega inicialmente até 16 mensagens e permite pedir as anteriores. Memoriza a altura de mensagens estáveis para pular a apresentação fora da área visível. A linha do tempo conserva até 64 operações e a equipe até 128 agentes por conexão. Um resultado individual guarda até 2.048 caracteres. Os rascunhos, operações e detalhes de equipe duram durante o uso da janela. A restauração em disco recupera o texto da conversa e o último desfecho conhecido.

O tempo de cada subagente começa na observação do primeiro evento. O Codex deste ensaio informou nomes, operações e respostas, mas omitiu o texto de algumas delegações. Nessas entradas o painel informa a ausência do pedido. O indicador de equipe depende de eventos identificáveis. O Antigravity usa os eventos disponíveis no ACP. O chat oferece interrupção da execução local por tarefa. O controle individual de cada subagente, percentuais de progresso e custos dependem de suporte específico do provedor. A execução nativa em Wayland e a delegação ao vivo no Claude e no Antigravity seguem pendentes nesta revisão.

## Verificações reproduzíveis

Os 28 testes Rust passaram, incluindo o teste com o executável local do ai-memory, dois pedidos de aprovação simultâneos, cancelamento de um pedido específico, parentesco entre três níveis, leitura de 144 mensagens em uma janela compacta e retorno ao fim depois de receber texto. O teste gráfico verificou que a falha de uma tarefa e a interrupção da outra conservam as respectivas respostas parciais, encerram o PID correto e preservam o rascunho. As recusas, o limite do perfil Claude e as trocas entre provedores foram exercitados com executáveis de teste em diretórios temporários. [Aprovação no ensaio gráfico de protocolo](decisao-teste.png)

Em Linux com Xvfb e xdotool instalados, execute a partir da raiz do código-fonte.

```sh
cargo build --release --locked
cargo test --release --locked
cargo clippy --release --locked --all-targets -- -D warnings
xvfb-run -a python3 scripts/validate_chat.py
xvfb-run -a python3 scripts/validate_chat.py --claude
xvfb-run -a python3 scripts/validate_chat.py --experience --measure /tmp/clodagy-historico.json
```

Para incluir o teste opcional do ai-memory, defina `CLODAGY_AI_MEMORY` com o caminho do executável instalado e rode `cargo test --release --locked -- --include-ignored`. Para repetir a tarefa com o Codex, copie os relatórios de `docs/memoria/` para uma pasta de projeto, crie a skill descrita no ensaio anterior e envie o pedido visível na captura. [Configuração da skill](../README.md)

## Memória e CPU observadas

Ubuntu 26.04.1 LTS x86-64, kernel 7.0.0-44-generic, build Rust de produção, renderização OpenGL por software com dois threads. A tarefa real usou uma janela de 1160 × 770 no Xephyr. O ensaio gráfico com histórico longo usou Xvfb a 1130 × 740, dois chats na mesma pasta e uma CLI de protocolo de teste. O ai-memory estava desativado nessas amostras.

| Cenário | PSS app e supervisor | PSS CLI e filhos | PSS total | CPU app | CPU CLI |
| --- | ---: | ---: | ---: | ---: | ---: |
| Antes da primeira mensagem | 51,11 MiB | 0 MiB | 51,11 MiB | 0,00% | 0,00% |
| Durante o turno real de comparação | 76,09 MiB | 812,74 MiB | 888,83 MiB | 0,00% | 6,42% |
| Após a resposta, conexão real aberta | 76,09 MiB | 801,94 MiB | 878,03 MiB | 0,00% | 0,00% |
| Histórico de 144 mensagens em repouso, build distribuída | 57,84 MiB | 8,24 MiB | 66,09 MiB | 0,00% | 0,00% |

O ensaio real antecedeu os dois últimos ajustes de apresentação, que limitaram a rolagem lateral ao bloco largo e mantiveram o cursor de edição visível em repouso. Com a mesma carga de 144 mensagens e o campo focado, o cursor piscante solicitava redesenhos periódicos. Na janela de amostragem após a navegação, o aplicativo passou de 13,09% de CPU para 0,00% com o cursor fixo. Esse resultado se aplica ao ensaio em software descrito acima.

O coletor leu `/proc/PID/smaps_rollup` e os contadores de CPU de cada processo a cada 200 ms por cerca de dois segundos em cada cenário. A tabela traz o maior PSS observado por grupo e o maior total simultâneo. A CPU representa a média no intervalo em unidades de um núcleo. Zero indica ausência de ticks medidos durante a janela. [Medição da tarefa real](medicao-codex.json) · [Histórico com cursor piscante](medicao-cursor-anterior.json) · [Histórico com cursor fixo](medicao-historico.json)

Uma próxima melhoria é manter um histórico local opcional das delegações concluídas. Hoje é possível reler a resposta do agente principal depois de fechar o aplicativo. Consultar novamente a atribuição e o resultado individual de cada subagente exigiria uma política de retenção própria para esses dados.
