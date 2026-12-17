# Clodagy 0.32.0 · Equipes e retomada de conversas

Com uma conversa selecionada, use **Ctrl+Alt+E → Usar exemplo**. O exemplo prepara uma implementação seguida de revisão e testes em paralelo. Defina o objetivo e confira as etapas antes de iniciar. A [equipe do ensaio](chat/fase-6/equipe.png) acrescenta uma quarta etapa de entrega que depende da revisão e dos testes. Veja o [guia de equipes](../README.md#executar-uma-equipe).

## O que foi verificado

- **Delegação.** O catálogo do perfil foi consultado sem enviar a tarefa. O mesmo perfil Codex abriu outra conversa, com modelo e esforço definidos desde o primeiro turno. Também foi exercitada a delegação entre perfis diferentes. [Seleção de modelo e esforço](chat/fase-6/modelo.png)
- **Execução.** A equipe continuou no projeto de origem durante uma troca de projeto. Quando a revisão falhou, os testes terminaram e a entrega foi bloqueada. Cancelar a espera preservou a etapa já em execução. [Falha e dependência bloqueada](chat/fase-6/resultado-claro.png) · [Cancelamento](chat/fase-6/cancelada.png)
- **Retomada.** Encerrar o processo durante a primeira etapa e reabrir marcou as quatro etapas como interrompidas. A CLI de teste registrou somente o envio inicial. O histórico permaneceu acessível após reabrir uma equipe concluída. [Execução interrompida](chat/fase-6/interrompida.png) · [Histórico de subagentes](chat/fase-6/historico.png) · [Janela de 500 × 430](chat/fase-6/compacta.png)
- **Mensagens.** Uma tarefa com aba fechada conservou o rascunho. Uma resposta recebida em outro projeto continuou pendente de leitura após reiniciar. A busca em **Ctrl+Alt+K → Mensagens** permitiu ler a resposta e localizar uma mensagem arquivada. O rascunho foi enviado uma vez, após ação explícita. [Rascunho](chat/fase-6/retomada-rascunho.png) · [Busca](chat/fase-6/retomada-busca.png) · [Mensagem encontrada](chat/fase-6/retomada-mensagem-exata.png)
- **Regressões.** Os ensaios gráficos também cobriram navegação nos dois temas, terminal, tmux, fila, comparação A/B, prévia de página local em Chromium, OpenCode via ACP e comentários na revisão de arquivos.

## Medições no Linux

Os dois binários receberam uma rajada de 14.942.208 bytes com quatro terminais abertos. Os valores da tabela medem o processo do Clodagy. O PSS contabiliza a parcela proporcional da memória compartilhada. Uma utilização de 100% de CPU equivale a um núcleo lógico.

| Cenário | 0.31.0 | 0.32.0 |
| --- | ---: | ---: |
| CPU em repouso com quatro terminais | 0,00% | 0,00% |
| Memória em repouso com quatro terminais | 109,47 MiB | 109,92 MiB |
| CPU durante a rajada | 141,74% | 134,08% |
| Memória durante a rajada | 111,67 MiB | 112,17 MiB |
| Memória após oito ciclos de abertura e fechamento | 111,79 MiB | 112,30 MiB |

Uma rodada por binário permite observar a carga naquele ambiente. A variação entre execuções e o desempenho em uma sessão longa precisam de novas medições. [Dados da 0.31.0](chat/fase-6/terminais-0.31.0.json) · [Dados da 0.32.0](chat/fase-6/terminais-0.32.0.json)

## Ambiente e limites

- Rust 1.93.1, perfil de distribuição, dependências fixadas, formatação e Clippy sem avisos. Passaram 183 testes em Rust, incluindo as integrações locais com tmux e ai-memory.
- Ubuntu 26.04.1 LTS, Linux x86-64, X11 virtual com renderização por software. O executável referencia símbolos da glibc 2.43. A compatibilidade com distribuições anteriores permanece em aberto.
- As conversas gráficas usaram perfis de teste em pastas temporárias. O Clodagy continua usando as CLIs instaladas e a autenticação de cada perfil. A resposta real de um perfil autenticado do OpenCode ficou para uma validação posterior.
- Até 32 equipes reutilizáveis, com uma a oito etapas e uma execução por projeto. As etapas operam na pasta da conversa principal. Para alterações no mesmo arquivo, prefira execução sequencial ou delegações individuais em worktrees distintas. O compartilhamento de respostas começa desativado. Quando autorizado, inclui até 3 KiB por dependência direta.
- O rascunho salva o texto localmente. Ao reabrir, escolha novamente os anexos e a skill. Os detalhes do histórico dependem dos eventos informados por cada CLI.
