# Clodagy 0.33.0 · Fase 7

## Equipes

[Antes, na versão 0.32.0](chat/fase-6/equipe.png) · [Mapa e resultado da entrega](chat/fase-7/equipe.png) · [Revisão com falha no tema claro](chat/fase-7/falha.png) · [Janela estreita](chat/fase-7/compacta.png)

![Fluxo da equipe de teste com a entrega selecionada](chat/fase-7/equipe.png)

Use **Ctrl+Alt+E**. Cada seta liga uma etapa à que aguarda seu resultado. No exemplo, a revisão e os testes [aguardam a implementação](chat/fase-7/em-execucao.png). Uma revisão com falha impede a entrega e preserva o resultado dos testes. Clique em uma etapa para [ler o resumo](chat/fase-7/etapa.png). O ícone de conversa leva diretamente à subtarefa. A última resposta exibida pode incluir uma continuação manual na mesma conversa.

A organização por projeto tomou como referência a [demonstração do Orca](https://orca.dev/). O painel de detalhes ao lado da lista segue a lógica de navegação entre [conversas do T3 Code](https://t3.codes/docs/thread-sidebar). A visualização de etapas e dependências segue a convenção do [grafo do GitHub Actions](https://docs.github.com/en/actions/monitoring-and-troubleshooting-workflows/monitoring-workflows/using-the-visualization-graph). A implementação é nativa do Clodagy e usa as CLIs locais.

## Desempenho medido

A comparação usou a mesma máquina Ubuntu 26.04.1 LTS, X11 virtual e renderização por software com quatro threads Mesa. As CLIs de teste geraram a saída dos terminais e as respostas dos agentes. As medições são locais. Uma rodada por versão permite observar a carga no cenário ensaiado, com variação esperada entre rodadas.

| Cenário | 0.32.0 | 0.33.0 |
| --- | ---: | ---: |
| CPU do Clodagy e Chromium com preview oculto | 89,70% | 5,55% |
| CPU do aplicativo com quatro terminais parados | 0,00% | 0,00% |
| Memória proporcional do aplicativo com quatro terminais parados | 109,92 MiB | 109,75 MiB |
| CPU do aplicativo durante a rajada | 135,65% | 133,25% |
| Memória proporcional do aplicativo durante a rajada | 112,17 MiB | 111,94 MiB |
| Troca de aba com histórico longo, mediana | 31,43 ms | 30,38 ms |
| Troca de aba com histórico longo, percentil 95 | 46,79 ms | 44,90 ms |

- **Preview.** A página de teste local alterava um contador 20 vezes por segundo. Com a prévia oculta por cerca de três segundos, o Clodagy suspendeu as capturas e a transmissão de imagens. O Chromium continuou executando a página. Ao retornar, a visualização foi retomada sem novo carregamento. A CPU foi medida em relação a um núcleo lógico. [Ensaio anterior](chat/fase-7/preview-0.32.0.json) · [Ensaio atual](chat/fase-7/preview-0.33.0.json)
- **Terminais.** A rajada gerou 14.942.208 bytes. O processo passou a consumir lotes de até 64 KiB. O teste de PTY em aba oculta conferiu entrada, redimensionamento, caracteres UTF-8, sequências ANSI, resposta ao terminal e saída final. A CPU do aplicativo inclui os supervisores. O PSS contabiliza a parcela proporcional da memória compartilhada. [Dados da 0.32.0](chat/fase-7/terminais-0.32.0.json) · [Dados da 0.33.0](chat/fase-7/terminais-0.33.0.json)
- **Histórico.** Foram 40 alternâncias após quatro aquecimentos entre duas tarefas com 160 mensagens e 64 resultados de subagentes em cada uma. O tempo inclui o clique e a identificação da mudança na tela. A primeira passagem usa alturas estimadas para os itens ainda fora da janela. A barra de rolagem pode mudar de tamanho durante a leitura. Um bloco Markdown muito extenso ainda pode ser desenhado inteiro quando entra na área visível. [Histórico anterior](chat/fase-7/historico-0.32.0.json) · [Histórico atual](chat/fase-7/historico-0.33.0.json)
- **Muitas tarefas.** Com 200 tarefas em um projeto, 24 mensagens por tarefa e duas abas abertas, a troca levou 31,45 ms na mediana e 46,35 ms no percentil 95. [Amostras das trocas](chat/fase-7/abas.json)

## Recuperação e limites

O ensaio encerrou o processo durante um turno com uma CLI simulada. A reabertura sinalizou interrupção e preservou o pedido sem reenviá-lo. O ensaio de corrupção verificou a recuperação a partir de uma cópia válida e a preservação do arquivo danificado. A proteção cobre o último estado gravado. Texto ou respostas parciais que existiam apenas na memória podem se perder. O arquivo de recuperação local não protege contra perda de disco.

## Verificações do pacote

- Rust 1.93.1, compilação de distribuição com dependências fixadas. Formatação e Clippy passaram. Os 195 testes passaram, incluindo os de tmux e ai-memory.
- Os 17 ensaios gráficos passaram. A seleção de uma etapa no mapa abriu a conversa correta sem enviar mensagens. Os testes também cobriram falha, cancelamento, troca de projeto, reinício, rascunhos, aprovação, busca, revisão, fila de validação e comparação A/B.
- A versão do símbolo mais recente exigido pelo executável caiu de glibc 2.43 para 2.35. O teste usou o carregador, a glibc, a biblioteca matemática e a pilha X11 extraídos dos pacotes oficiais do Ubuntu 22.04. A janela abriu, recebeu atalhos, mudou de tela e fechou normalmente. O kernel e o servidor X permaneceram os do ambiente de teste. [Janela com bibliotecas do Ubuntu 22.04](chat/fase-7/jammy.png)
- O suporte a outras distribuições, drivers gráficos e versões de kernel depende de testes nesses ambientes. A autenticação e o consumo continuam sob responsabilidade de cada CLI. O teste do OpenCode usou um perfil simulado. A resposta real com login permanece adiada.
