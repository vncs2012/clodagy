# Clodagy 0.34.0 · Fase 8

## Painel global

**Ctrl+Alt+1** abre a visão de todos os projetos. A fila de atenção destaca decisões, falhas e respostas para revisar. Uma tarefa pode ter mais de um terminal. Uma sessão tmux conectada conta uma vez. O filtro de estado afeta a lista, preservando os totais do projeto escolhido. Confira também a [janela de 500 × 430](chat/fase-8/painel-500.png).

![Painel de cinco projetos em um ambiente de teste](chat/fase-8/painel.png)

## Pipelines em Equipes

**Ctrl+Alt+E** abre as equipes. O objetivo reutilizável aceita parâmetros como `{{modulo}}`. O modelo mantém o marcador mesmo depois de uma execução. A prévia apresenta o objetivo já preenchido. A execução requer confirmação e cada envio pode consumir cota da CLI local.

No ensaio, a implementação liberou os testes automaticamente e deixou a revisão aguardando a ação **Liberar etapa**. A entrega precisou das duas conclusões. O registro da CLI de teste confirmou dois envios antes da liberação e quatro depois da conclusão. Tanto o cancelamento quanto a reinicialização durante a espera mantiveram o total em dois envios.

![Revisão aguardando liberação com testes concluídos](chat/fase-8/pipeline.png)

## Checkpoints e integração

**Ctrl+Alt+Z** abre o histórico Git da tarefa. Os ensaios gráficos criaram um checkpoint, alteraram um arquivo rastreado, restauraram o conteúdo anterior e usaram a cópia automática para recuperar a edição. Depois do commit em uma worktree de teste, a integração avançou a branch principal e manteve a de origem. Em ambas as operações, clicar no botão sem marcar a confirmação preservou o destino.

[Revisão da restauração](chat/fase-8/revisar-checkpoint.png) · [Revisão da integração](chat/fase-8/integrar.png)

- O snapshot manual cobre a árvore inteira de arquivos rastreados, até 64 MiB de conteúdo. Não restaura o histórico do chat, o índice ou arquivos não rastreados. Os dados ficam no diretório Git da worktree, sem expiração automática. Podem conter dados sensíveis.
- Os testes em repositórios descartáveis verificaram mudanças entre a prévia e a gravação, isolamento por tarefa e worktree, índice alterado, arquivos binários, permissões, links, conflitos e colisão com arquivo ignorado.
- A integração revisa apenas commits. As duas árvores precisam estar limpas. O avanço direto e o merge local sem conflitos foram exercitados com Git 2.53.0. Branches divergentes exigem suporte a `git merge-tree --write-tree`. O Clodagy não executa hooks nessa integração nem publica commits. Use o terminal se o projeto exigir verificações em hooks ou drivers personalizados.

## Relatórios

A aba **Relatórios** do Painel agrupa dados por projeto ou agente. [Histórico completo](chat/fase-8/relatorios-claro.png) · [Agentes nos últimos sete dias](chat/fase-8/por-agente.png) · [Visualização compacta](chat/fase-8/relatorio-500.png)

O CSV de cinco projetos simulados somou 18.000 tokens em dois perfis. O filtro de sete dias reteve três tarefas com 7.200 tokens. A verificação incluiu os totais da área de transferência e a ausência do texto de uma mensagem. As estimativas de custo dependem das medições das CLIs. Mensagens sem data ficam fora dos intervalos de 7 e 30 dias. O histórico de turnos é limitado aos últimos 100 registros por conversa. A visão completa usa também os totais acumulados.

## Validação da versão

- Rust 1.93.1, compilação release com dependências travadas. Passaram 219 testes, incluindo os casos de PTY, persistência, fila e recuperação. A formatação e o Clippy com avisos tratados como erro passaram.
- Os 22 cenários gráficos registraram código de saída zero. A regressão cobriu equipes, interrupção, recuperação, delegação entre perfis, navegação, terminal, tmux, fila de validações, comparação A/B, preview e comentário de revisão.
- Os ensaios gráficos usaram X11 virtual, renderização por software e configurações temporárias. Foram conferidos os dois temas, janelas compactas, alternância de projetos e os atalhos do painel e do histórico Git. Os perfis de IA foram simulados. A verificação com OpenCode autenticado ficou adiada.
- O binário Linux x86-64 abriu com glibc 2.35 e X11 extraídos do Ubuntu 22.04. O teste conferiu as bibliotecas carregadas, navegação por atalho e encerramento. O kernel e o servidor X eram do ambiente de testes. Esse ensaio não cobre uma instalação completa do Ubuntu 22.04.

## Desempenho da troca de abas

Cada cenário usou duas abas abertas e 40 alternâncias após quatro aquecimentos. O intervalo vai do clique até a mudança da imagem da conversa. A memória proporcional do processo (PSS) foi lida antes das trocas. As medições vêm de uma rodada local em X11 virtual com renderização por software. Incluem variação do ambiente e não medem a latência das CLIs.

| Cenário | Mediana | Percentil 95 | PSS antes das trocas |
| --- | ---: | ---: | ---: |
| 2 tarefas com 24 mensagens cada | 30,87 ms | 44,39 ms | 101,35 MiB |
| 200 tarefas com 24 mensagens cada | 29,85 ms | 47,34 ms | 103,69 MiB |
| 2 tarefas com 160 mensagens e 64 resultados de subagentes cada | 30,80 ms | 45,19 ms | 101,92 MiB |

[Amostras com 2 e 200 tarefas](chat/fase-8/abas.json) · [Amostras com histórico longo](chat/fase-8/historico.json)

Os comandos para reproduzir os testes estão no [guia](../README.md#testes-gráficos-de-navegação).
