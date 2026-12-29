# Clodagy

[English quickstart](README.en.md) · [Grok Build](docs/GROK-BUILD.md) · [Equipe Bugnaldo](examples/teams/README.md) · [MIT OR Apache-2.0](LICENSE.md)

O Clodagy é um aplicativo de desktop para quem usa agentes de terminal no Linux e precisa organizar o trabalho por projeto. Cada aba é uma tarefa, com ou sem projeto. A interface em português reúne conversas, terminais independentes e revisão de alterações Git. Uma tarefa pode trabalhar na pasta do projeto ou em uma Git worktree própria.

![Conversa da Oficina com o comando, a pasta e as opções de autorização lado a lado](docs/layout-2027/trilha/permissao.png)

*Projeto Oficina com dados fictícios e agente simulado.* [Veja a tarefa, a revisão Git e a equipe em ação](docs/layout-2027/README.md)

## Comece aqui

Esta branch contém a prévia 0.65.0. Para testar o novo layout de Equipes, [compile esta revisão](#desenvolvimento-e-distribuição). Os pacotes publicados podem corresponder a uma versão anterior.

1. No Linux x86-64, baixe o `.deb` para Ubuntu ou o `.tar.gz` portátil e o `SHA256SUMS` da mesma versão. [Lançamentos no GitHub](https://github.com/vncs2012/clodagy/releases) · [Instalação e verificação](#instalação-no-linux-x86-64)
2. Instale uma CLI compatível, como Claude Code, Codex CLI, Antigravity CLI, OpenCode ou Grok Build. Conclua o login na própria CLI quando a ferramenta exigir. [Agentes locais](#agentes-locais)
3. Clique em **Abrir pasta de projeto**, escolha um perfil e selecione **Configurar tarefa**. Confira a pasta. Use **Iniciar conversa** para escrever no Clodagy ou **Abrir terminal** para trabalhar na própria CLI. [Primeira tarefa](#abrir)

[Guia interativo](docs/chat/guia/index.html) · [Tutorial ilustrado em PDF da versão 0.48.0](docs/chat/guia/Guia-Clodagy-0.48.0.pdf) · [Validação da versão 0.65.0](docs/VALIDACAO-0.65.0.md) · [Como contribuir](https://github.com/vncs2012/clodagy/blob/main/CONTRIBUTING.md)

## English overview

Clodagy is a Linux desktop workspace for developers who use locally installed coding agent CLIs. It groups conversations, terminals, and Git change review by task. Its interface is in Brazilian Portuguese. For Linux x86-64, download a package, configure your agent CLI, and open a project folder to start a task. [Downloads](https://github.com/vncs2012/clodagy/releases) · [Build from source](#desenvolvimento-e-distribuição) · [Contributing](https://github.com/vncs2012/clodagy/blob/main/CONTRIBUTING.md)

## Licença

O código próprio do Clodagy está disponível sob MIT ou Apache 2.0, à sua escolha. O aviso de licença descreve o alcance e identifica os materiais que seguem termos próprios. [Licença do Clodagy](LICENSE.md) · [Avisos de terceiros](THIRD_PARTY_NOTICES.md)

## Encontrar tarefas e pendências

Na barra superior, **Tarefas** volta ao projeto atual. O ícone da barra lateral abre ou recolhe a lista de projetos. A lupa busca em todos os projetos, inclusive nas tarefas com aba fechada e nas finalizadas. Os ícones à direita abrem **Agentes locais** e **Preferências**.

| Atalho | Ação |
|---|---|
| **Ctrl+Alt+1** | Abrir o Painel, com Visão geral, Relatórios, Mosaico, Agendamentos e Diagnóstico. |
| **Ctrl+Alt+Z** | Em Tarefas, revisar checkpoints e a integração da branch da tarefa ativa. |
| **Ctrl+Alt+K** | Em **Tarefas**, buscar por nome, projeto, perfil ou branch. Em **Mensagens**, buscar o texto de uma conversa. Use ↑ e ↓ para escolher, Enter para abrir ou Esc para cancelar. |
| **Ctrl+Alt+E** | Abrir Equipes, conversar com os agentes ou acompanhar uma execução. |
| **Ctrl+Alt+I** | Mostrar pendências de todos os projetos. Filtre por projeto, situação ou texto. Esc volta ao trabalho. |
| **Ctrl+Alt+D** | Alternar entre autorizações de CLIs e decisões das equipes. |
| **Ctrl+Alt+B** | Voltar à área de trabalho. |
| **Ctrl+Alt+T** | Abrir um terminal com o perfil selecionado. |
| **Ctrl+Alt+U** | Ver validações em execução e cancelar uma espera. |
| **Ctrl+Alt+L** | Editar ou executar receitas do projeto. |
| **Ctrl+Alt+M** | Comparar duas tentativas no projeto atual. |
| **Ctrl+Alt+S** | Ver, reconectar ou encerrar terminais persistentes. |

A busca de tarefas lê a branch atual pelo Git local em segundo plano e também procura pela branch de criação das worktrees. Combine termos como `loja codex cadastro`. A busca em **Mensagens** encontra as palavras na mesma mensagem e abre o trecho no histórico salvo, inclusive em tarefas finalizadas ou com aba fechada. Os rascunhos ficam fora da pesquisa.

Cada tarefa individual conta uma vez nas pendências. Uma equipe pode ter várias decisões na mesma rodada. **Sua decisão** tem prioridade sobre **Falhas** e **Para revisar**. A ordem dentro de cada grupo usa a criação da tarefa. Quando uma resposta termina em segundo plano, o Clodagy guarda a marca **Para revisar** até você abrir a conversa, mesmo que reinicie o aplicativo.

Em **Pendências**, selecione a tarefa e pressione **Enter**. Nas janelas estreitas, clique diretamente na linha. A decisão é tomada na conversa de origem ou pelo painel remoto já habilitado. Os dois usam o mesmo pedido, que sai da fila quando a resposta é encaminhada. O rodapé conta conversas conectadas e terminais em execução separadamente.

O filtro **De equipes** reúne planos para revisar, liberações de etapas e pareceres manuais. As linhas indicam há quanto tempo a decisão aguarda resposta e quantas etapas dependem dela, incluindo as dependências indiretas. Um plano ainda sem confirmação conta todas as etapas propostas. Em **Buscar pendências**, procure o projeto, a equipe, a função ou parte do objetivo. Clique na linha para abrir o plano ou a etapa exata em **Equipes**. A confirmação continua na tela de origem. Verificações automáticas em andamento ficam fora da lista de decisões.

![Parecer de QA com uma etapa aguardando a decisão](docs/chat/produtividade/12-parecer.png)

As capturas desta seção vêm de testes locais com projetos temporários e uma CLI simulada. A interface usa as CLIs instaladas e mantém a autenticação de cada ferramenta.

## Painel e relatórios

Em **Painel → Visão geral**, filtre por projeto para conferir as tarefas, os perfis em atividade e os terminais vinculados. Uma sessão persistente desconectada continua na contagem se o processo estiver vivo. O seletor de estado e os três atalhos de atenção filtram a lista abaixo dos totais. Clique em **Abrir tarefa** para ir à conversa ou ao terminal.

![Painel com falha e revisão pendente em projetos distintos](docs/chat/fase-8/painel.png)

Em janelas estreitas, o filtro abre uma [lista com os nomes completos](docs/chat/fase-9/seletor-escuro.png). Passe o ponteiro sobre um projeto para ver a pasta. Depois da seleção, o campo abrevia os nomes longos para deixar os outros filtros acessíveis. O mesmo vale para **Relatórios** e **Pendências**.

Em **Relatórios**, escolha um projeto e o histórico completo ou os últimos 7 ou 30 dias. Compare projetos ou agentes e clique em **Copiar CSV** para copiar os totais à área de transferência. Os valores de custo, equivalência na API e crédito ficam em colunas distintas, em milionésimos da unidade. A exportação contém os nomes dos grupos, sem mensagens e sem caminhos das pastas.

O estado de finalização é o atual. O filtro de período usa mensagens e medições datadas. O histórico completo inclui o consumo acumulado anterior aos turnos ainda retidos. Um traço na tela e um campo vazio no CSV indicam ausência de medição. Veja **Cobertura dos dados** para conferir os limites. Os valores em dinheiro são estimativas, sujeitos aos dados de cada CLI.

### Agendamentos

Entre em **Painel → Agendamentos → Novo agendamento**. Escolha uma tarefa avulsa com mensagem e perfil de conversa ou uma equipe salva com objetivo. Se o objetivo tem parâmetros, preencha os valores na criação. O agendamento guarda sua própria cópia da equipe. Para incorporar mudanças feitas depois, edite o agendamento e selecione a equipe novamente.

Escolha o projeto ou **Sem projeto**. Cada disparo cria uma conversa em segundo plano sem mudar a aba atual. Sem projeto, o Clodagy cria uma pasta própria para cada conversa. Para o Claude Code selecione um projeto, pois é preciso autorizar a pasta. Uma equipe agendada usa a pasta compartilhada e conserva as dependências, os pareceres, as liberações manuais e os checkpoints aplicáveis. O Clodagy não repassa automaticamente as respostas entre etapas desta rodada.

Quando uma execução agendada termina, o Clodagy libera as conexões ociosas das conversas que ficaram em segundo plano, inclusive as das etapas da equipe. O histórico e o identificador de sessão informado pela CLI ficam salvos. Abas abertas, tarefas visíveis no Mosaico e conversas com mensagens na fila mantêm a conexão. Se um agente ainda está trabalhando ou espera uma decisão, o Clodagy aguarda antes de liberar os recursos.

![Agendamentos de equipe e tarefa com histórico de execução](docs/chat/rotinas/agenda.png)

Escolha **Uma vez**, **Em intervalos**, **Diariamente** ou **Semanalmente**. Os horários seguem o relógio local. O intervalo mínimo é um minuto. Revise a mensagem, as permissões, a pasta e a frequência antes de salvar.

- **Pedir confirmação** é o padrão. O número sobre **Painel** indica ocorrências pendentes. Revise a execução ou pule a pendência.
- **Executar automaticamente** autoriza o envio às CLIs enquanto o Clodagy estiver aberto, inclusive com a janela oculta. Essa opção pode consumir cota e alterar arquivos de acordo com as permissões dos perfis. Ao reiniciar o aplicativo ou retomar uma agenda pausada, use **Ativar automático** para renovar a autorização.
- **Executar agora** antes do horário cria uma execução extra. Quando há uma pendência, consome a ocorrência e calcula o próximo horário futuro. Não há reenvio em lote. Uma execução automática não se sobrepõe à anterior do mesmo agendamento.
- **Últimas execuções** guarda até 12 registros por agendamento. Clique na data para abrir a conversa. Remover um agendamento preserva as conversas que ele criou.

É possível manter até 32 agendamentos neste perfil. Com o aplicativo fechado não há serviço em execução. Uma autorização pendente precisa ser revisada no aplicativo. Se o Clodagy não puder gravar o registro antes do disparo ou detectar uma alteração na identidade da pasta ou do executável autorizado, interrompe o envio.

### Diagnóstico das CLIs e sessões

Abra **Painel → Diagnóstico** ou **Agentes locais → Diagnósticos**. O resumo indica quantos perfis estão disponíveis. Em **CLIs e perfis**, filtre o inventário local e use **Verificar novamente** após corrigir o caminho ou a instalação. A verificação reaproveita a detecção do Clodagy. A presença do executável não comprova login, acesso a um modelo ou saldo de cota.

Em **Sessões**, filtre por projeto e estado, abra a tarefa ou confira os terminais persistentes. **Orientações** reúne sugestões para os problemas mais comuns. **Copiar relatório** inclui a versão do Clodagy, categorias, contagens gerais e disponibilidade do tmux. Nomes de tarefas e perfis, caminhos, conteúdo de conversas, argumentos e credenciais ficam fora do relatório.

### Economia das equipes

No **Painel → Relatórios**, selecione **Economia das equipes**. Use os filtros de período e projeto e compare **Por equipe**, **Por agente** ou **Por papel**. A visão por agente usa o perfil, modelo e esforço registrados na etapa. A visão por papel separa, por exemplo, Triagem, Implementação e QA mesmo quando todos usam o mesmo perfil. Os grupos preservam a equipe e o projeto de origem.

![Consumo medido e estimativa das etapas não repetidas](docs/chat/inteligencia/economia.png)

| Indicador | Interpretação |
|---|---|
| Etapas iniciadas | Tarefas de agentes que começaram na rodada. Um rascunho gerado por falha local de envio fica de fora. |
| Tokens medidos | Entrada sem cache, leitura e gravação de cache e saída, conforme a CLI informou. A leitura de cache já faz parte da soma. |
| Etapas não repetidas | Etapas concluídas na rodada imediatamente anterior que ficaram fora da retomada ou correção. A nova rodada precisa ter iniciado ao menos uma etapa. |
| Economia estimada | Soma dos tokens registrados nas etapas não repetidas que tinham medição. É uma referência histórica. Uma nova execução poderia gastar outro valor. |

Exemplo com dados simulados. A equipe consumiu 795 tokens em três etapas. Na correção, deixou de repetir a triagem e usou 530 tokens em duas etapas. O relatório mostra **1.325 tokens medidos** e **265 tokens de economia estimada**, com base no consumo anterior da triagem. Os 265 não são descontados do uso medido, do limite da execução ou da cota.

O período considera o início de cada rodada. O relatório usa a rodada atual e até 24 anteriores de cada chat de equipe ou fluxo tradicional no projeto. Os dados são dos agentes das etapas. Não incluem o planejamento, a síntese nem mensagens posteriores nas conversas individuais. O relatório geral de produtividade usa outro escopo, com os registros das conversas.

**Cobertura dos dados** identifica lacunas, inclusive retomadas antigas que não guardaram quais etapas ficaram de fora. Uma medição pode ser parcial se faltar o preço, mesmo havendo tokens. Um traço ou um campo numérico vazio no CSV indica ausência de valor. **Copiar CSV** respeita os filtros e o agrupamento e inclui as contagens de cobertura, sem os textos das instruções, evidências e conversas.

### Mosaico de tarefas

Em **Painel → Mosaico**, escolha **2 tarefas** ou **4 tarefas**. Clique em **Fixar tarefa**, filtre pelo projeto ou procure o nome. Use **Trocar** para substituir um cartão e **Desafixar** para liberar a posição. Ao voltar para duas tarefas, as duas últimas posições ficam guardadas. O Clodagy salva a seleção neste computador e abre o Painel pela Visão geral.

Cada cartão resume a situação, o trabalho em andamento e a atividade recente, conforme os dados disponíveis. **Abrir decisão** vai ao plano, à liberação ou ao parecer da etapa. **Abrir aprovação** mostra o pedido completo da CLI e aguarda sua escolha. Fixar uma tarefa não envia mensagens. Para terminais, o cartão informa o estado do processo. Use **Abrir tarefa** para ver a saída completa.

![Mosaico com quatro tarefas de três projetos](docs/chat/paralelismo/mosaico.png)

## Acompanhar uma tarefa no chat

O Clodagy salva o texto do rascunho no computador. Ao fechar a aba ou sair, você pode retomar o texto na mesma tarefa e escolher quando enviar. Confira os anexos e a skill antes do envio. Essas seleções precisam ser feitas novamente depois de reabrir.

No campo de mensagem vazio, digite `/` e parte do nome ou da descrição de uma skill. Use **↑** e **↓** para navegar e **Enter** para anexá-la. O foco volta à mensagem. **Esc** devolve o texto digitado ao rascunho, inclusive a barra. Para escolher uma skill depois de começar a escrever, abra **+ → Escolher skill**. A skill escolhida aparece acima do texto. Clique no **×** para removê-la. O rodapé da caixa reúne perfil, modelo, esforço e envio. Envie com **Ctrl+Enter** ou com a seta à direita.

No chat, **Ctrl+Enter** envia o rascunho. Quando o agente pedir autorização, confira o comando e a pasta. **Ver pedido completo** ou **Detalhes** abre os dados recebidos da CLI. Use a rolagem para ler pedidos longos.

**Permitir uma vez** autoriza o pedido atual. **Recusar** devolve uma negativa ao agente. **Cancelar pedido** envia o cancelamento à CLI. As opções dependem do agente. Para interromper a execução, use o botão quadrado e confira a confirmação. Com pouco espaço, o pedido ocupa o lugar do compositor e o rascunho reaparece após a decisão.

Em janelas largas, **+ Delegar** e o atalho para a resposta ficam no cabeçalho da conversa. O cartão **Resultados / Subagentes** aparece quando há uma proposta ou subagentes na sessão. Clique em **Alterações** ou no ícone de subagentes para abrir o painel de revisão. Alterne entre **Alterações**, **Equipe** e **Uso** sem perder o rascunho. Arraste a divisória para ajustar a largura. Em um painel estreito, a revisão ocupa a área da conversa. Pressione **Esc** para voltar. [Tarefa com dois subagentes e busca por skill na versão 0.9.0](docs/chat/subagentes/README.md).

O botão **Terminal** abre a CLI da tarefa abaixo da conversa. Arraste a divisória para ajustar a altura. Você pode ampliar, acoplar de novo ou recolher o terminal mantendo o processo, a saída e o rascunho. Em janelas baixas, o terminal usa a área inteira. Para encerrar a CLI, use o controle de parada.

Selecione a saída com o mouse e pressione **Ctrl+Shift+C** para copiar. Use **Ctrl+Shift+V** para colar texto. Quando a CLI estiver usando o mouse, segure **Shift** para selecionar ou abrir o menu do terminal. Para apontar a CLI para um arquivo local, arraste-o para o terminal ou use **Inserir caminho de arquivo…** no menu do botão direito. Se você já copiou arquivos no gerenciador, escolha **Colar caminhos de arquivos**. Os caminhos entram na linha atual com o escape necessário para nomes com espaços ou aspas, sem enviar Enter.

No Claude Code, pressione **Shift+Enter** para inserir uma quebra de linha no rascunho e **Enter** para enviar a mensagem.

Para anexar um print no terminal do Claude Code, copie a captura para a área de transferência e pressione **Ctrl+V** ou **Ctrl+Shift+V**. Você também pode escolher **Colar** no menu do botão direito. A imagem aparece no rascunho antes do envio.

Em Wayland, se o compositor entregar uma transferência vazia, o Clodagy usa `wl-paste` do pacote `wl-clipboard` para recuperar o print.

![Terminal local acoplado à conversa com rascunho](docs/chat/fase-2/terminal.png)

A validação do layout em Linux/X11 usa xdotool e Pillow e inclui navegação em uma conversa com 144 mensagens, troca entre duas tarefas e uso de quatro terminais. A medição em release amostrou PSS e CPU do aplicativo e das CLIs de teste a cada 200 ms. [Resultados por cenário](docs/chat/medicoes-layout-0.10.json).

### Fila de mensagens

Na conversa individual, abra **Fila de mensagens** acima do rascunho. Escolha **Nova mensagem**, escreva e clique em **Guardar**. Repita para montar a sequência. Com a fila pausada, use **Editar**, **Subir**, **Descer** ou **Excluir**. A fila guarda apenas texto. Anexos, a skill selecionada e o rascunho do campo principal ficam separados.

Use **Iniciar fila** quando a conversa estiver livre ou **Enviar após o turno** enquanto o agente trabalha. Cada conclusão permite enviar a próxima mensagem. **Pausar** suspende os próximos envios e mantém o turno atual. Cada envio pode consumir cota. A aba **Fila** na barra superior continua dedicada às validações. O chat do orquestrador mantém a revisão da distribuição para a equipe.

![Sequência de dois pedidos aguardando o agente concluir o turno](docs/chat/produtividade/02-agendada.png)

Falhas, interrupções e pedidos de autorização pausam a sequência. Durante uma autorização, responda à CLI antes de retomar a fila. Ao reabrir o Clodagy, a fila sempre começa pausada. Se aparecer **Envio anterior sem confirmação**, confira a conversa e os arquivos antes de escolher **Recolocar na fila** ou **Excluir**. O pedido pode já ter produzido efeitos. Se mudar a pasta ou o perfil, confira o novo destino antes de atualizar a mensagem.

### Conversa lateral

Em uma conversa individual, abra **⋯ → Conversa lateral…**. Também é possível usar **Perguntar sobre este trecho…** sob uma resposta ou expandir uma atividade e escolher **Perguntar sobre esta atividade…**. Edite a pergunta e o **Contexto a enviar**. Confira a prévia, especialmente se o comando ou a saída contiver dados sensíveis.

**Iniciar conversa lateral** abre uma sessão separada da CLI no painel **Equipe**, com o perfil, o modelo e o esforço da conversa principal. A sessão compartilha a pasta e as permissões do perfil. Alterações em arquivos podem afetar o trabalho principal. O primeiro envio leva a pergunta e os trechos revisados. A CLI pode carregar as próprias instruções locais e consumir cota.

![Pergunta na lateral enquanto o turno principal continua](docs/chat/produtividade/07-lateral.png)

Continue perguntando no painel ou use **Inserir sugestão no rascunho**. A resposta é acrescentada ao texto existente para você editar e decidir quando enviar. Em janelas estreitas, feche o painel com **Esc** para voltar ao chat principal.

## Controles da janela e da conversa

A barra de título acompanha o tema e inclui os controles de minimizar, maximizar e fechar. Arraste o espaço livre da barra superior para mover a janela ou use um clique duplo para maximizar e restaurar. Para usar a decoração do seu ambiente gráfico, abra o Clodagy com `--barra-do-sistema` antes do caminho opcional do projeto.

No canto superior direito da conversa, **···** abre as ações da tarefa. Ao lado, o ícone de ramificação abre **Subagentes** e mostra a contagem quando há execução ou decisão pendente. No compositor, clique no perfil de execução para ver as CLIs e perfis disponíveis. As iniciais identificam cada CLI e a marca à direita indica a seleção. [Identificação das CLIs](assets/agentes/README.md)

[Menu da tarefa na versão 0.18](docs/chat/menu-0.18.png) · [Seletor de perfis na versão 0.18](docs/chat/perfis-0.18.png)

## Organizar tarefas por estado

Na lateral, cada projeto tem suas próprias seções. **Em execução** mostra conversas durante um turno, subagentes nativos ativos informados pela CLI e tarefas com terminal em execução. A linha distingue um terminal aberto de um turno de chat. **Sua decisão** aparece no topo quando uma conversa recebe um pedido de autorização. **Em aberto** reúne as demais tarefas em andamento no projeto, inclusive rascunhos, respostas prontas para revisão, falhas e interrupções.

Quando terminar de revisar o trabalho, abra **··· → Finalizar tarefa** na conversa. No terminal, use **Ações → Finalizar tarefa**. Você também pode usar o botão direito sobre o nome na lateral. A ação fica disponível quando o turno e os processos de terminal da tarefa tiverem terminado. Para encerrar um terminal e manter a aba, use **Ações → Encerrar este processo**.

Só a sua marcação move a tarefa para **Finalizadas**. Você pode consultar o histórico, usar **Reabrir tarefa** ou enviar uma nova mensagem para retomar o trabalho. A marca é salva junto com o projeto. Clique no cabeçalho de uma seção para recolhê-la. A busca revela os resultados mesmo em seções recolhidas.

Ao selecionar uma pasta já conhecida, o Clodagy recupera as conversas salvas daquele projeto. **Fechar aba** guarda o histórico na lista de tarefas. Clique na conversa na lateral para reabrir a aba. Se o projeto estiver sem abas ao selecioná-lo novamente ou reabrir o aplicativo, a última conversa fechada volta em foco. A CLI volta a rodar quando você envia uma mensagem.

![Barra lateral do Clodagy com três tarefas no projeto Oficina](docs/chat/tarefas.png)

Captura da janela nativa em Linux/X11 durante o ensaio com uma CLI de teste local. A separação entre execução e finalização manual foi inspirada na barra lateral do T3 Code. [Imagem oficial do T3 Code](https://t3.codes/_astro/app-desktop.BHuzLVLF.webp) · [Organização das conversas no T3 Code](https://github.com/pingdotgg/t3code/blob/main/docs/user/thread-sidebar.md).

```sh
xvfb-run -a -s '-screen 0 1500x950x24' python3 scripts/validate_chat.py --task-list
```

### Receber avisos de tarefas em segundo plano

O Clodagy envia uma notificação do desktop quando uma conversa em segundo plano pede aprovação ou quando o turno do agente termina. Clique no aviso ou em **Abrir conversa** para ir direto à tarefa, mesmo que outro projeto esteja aberto.

Durante uma rodada em segundo plano, o Clodagy agrupa as decisões de equipe e o resultado da rodada no mesmo aviso enquanto ele estiver aberto e o serviço aceitar ações. **Abrir equipe** leva a uma decisão ainda pendente ou ao fluxo da rodada. Os pedidos de autorização das CLIs continuam individuais.

Os avisos funcionam com o Clodagy aberto e usam o serviço de notificações do Linux via D-Bus. O ambiente gráfico controla a apresentação e o suporte ao clique. No Wayland, trazer a janela para frente usa o token de ativação quando o serviço o fornece.

Em **Preferências → Privacidade**, **Ocultar nomes nos avisos do Linux** oculta os nomes de tarefas, equipes, cartões e projetos nos próximos avisos do desktop. O tipo do aviso e a ação para abrir continuam visíveis. A opção vem ativada em perfis novos; perfis anteriores começam desativados para manter o comportamento que já tinham. Ela vale somente para avisos novos do desktop.

### Revisar alterações e acompanhar PRs e MRs

Na conversa, clique em **Alterações** para ver a branch, a base da comparação e os arquivos modificados. O diff de cada arquivo reúne os commits da branch, as mudanças preparadas para commit e as mudanças na pasta de trabalho. Selecione um arquivo na lista lateral ou no seletor que aparece em painéis estreitos. Use **Copiar diff do arquivo** para copiar o patch ou **Atualizar alterações** para reler o Git.

Em **Alterações**, use **Ampliar** para ler linhas compridas e **Lado a lado** para restaurar a divisão. Abaixo de 795 pontos disponíveis para a conversa, a revisão usa toda a área. **← Conversa** ou **Esc** volta ao rascunho. O botão indica **← Sua decisão** se houver um pedido pendente. Passe o ponteiro sobre o nome abreviado para ver o caminho completo.

Para abrir um trecho citado pelo agente, clique em uma referência como `src/main.rs:50-55`. O leitor mostra o código da pasta da tarefa, com a linha ou o intervalo marcado e as linhas vizinhas. Se a tarefa tiver uma worktree, o leitor usa a versão dessa worktree. Pressione **Esc** para voltar ao chat.

Use **Último turno** para restringir a lista aos arquivos que mudaram entre duas leituras locais do Git. O filtro cobre o último turno observado nessa execução do Clodagy. A primeira leitura acontece em segundo plano e pode perder uma edição muito rápida. O diff continua mostrando a versão atual de cada arquivo e pode incluir mudanças anteriores ou de outro processo. Use **Todos** para revisar a pasta inteira.

Clique numa linha modificada ou de contexto para escrever um comentário. **Levar ao rascunho** confere a versão, o arquivo e o trecho. Se a versão mudou, volte ao diff, selecione a linha atual e reaproveite o texto. A referência local acompanha o comentário. O envio à CLI ocorre quando você envia a mensagem.

![Comentário associado a uma linha da alteração](docs/chat/fase-2/comentario.png)

O Clodagy compara a branch com a base do PR ou MR quando ela está disponível nas referências locais do Git. Para uma worktree criada pelo Clodagy, usa o início da tarefa como alternativa. Para outros projetos, tenta a branch padrão do remoto ou as referências locais de `main` e `master`. Se a base estiver indisponível, o painel mostra as mudanças locais.

No checkout próprio de uma tarefa, **Alterações** sinaliza caminhos que também mudaram em worktrees do mesmo projeto e repositório Git. O aviso mostra a outra tarefa e permite abri-la. A leitura compara o estado local de cada worktree com sua base registrada. Nas worktrees antigas sem base, a consulta cobre as alterações locais a partir de `HEAD`. O aviso descreve as alterações observadas no Git.

Em **Alterações** ou no menu **···**, abra **Pull request** ou **Merge request** para consultar a revisão da branch ou salvar seu link HTTPS. O link fica salvo na tarefa e pode ser aberto no navegador. Para consultar o status, use `gh auth login` no GitHub ou `glab auth login --hostname gitlab.exemplo.com` no GitLab, com o endereço do seu servidor. O painel mostra estados como **Rascunho**, **Aberto**, **Mesclado** e **Fechado**.

### Abrir o preview da tarefa

Na conversa, clique em **Preview** e salve o endereço HTTP ou HTTPS do projeto, como `http://localhost:3000`. Depois, **Abrir preview** exibe a página ao lado da conversa quando há largura suficiente. Em um painel estreito, **Voltar à tarefa** retorna ao chat. A URL inicial fica salva e continua disponível ao reabrir o Clodagy. O preview embutido usa o Chrome ou Chromium instalado no sistema. A barra também oferece **Abrir no navegador**.

Quando o preview deixa de aparecer na área de trabalho, o Clodagy suspende a captura e a transmissão de imagens. A página continua aberta no Chromium e pode usar CPU e memória. Voltar à aba reativa a visualização sem recarregar a página. Para encerrar a sessão do preview, use **Voltar à tarefa**.

Para comentar sobre a página, clique em **Selecionar trecho** e escolha um elemento. Escreva sua observação e use **Levar ao rascunho** para anexar a URL atual, o seletor e o texto do elemento à mensagem da mesma conversa. Revise a mensagem e envie ao agente pelo chat.

Use **··· → Editar URL do preview** para trocar o endereço ou limpe o campo e salve para removê-lo. No terminal, a edição fica no menu **Ações**.

## Receitas e fila de validações

Abra **Receitas** ao lado de **Projetos** ou pressione **Ctrl+Alt+L**. Salve um nome, uma pasta relativa ao projeto e o comando local a executar por `/bin/sh`. **Salvar** guarda a receita. **Executar** abre uma tarefa de terminal. Reabrir o projeto preserva as receitas e aguarda sua escolha antes de iniciar processos. As receitas ficam em texto no computador. Mantenha credenciais fora dos comandos.

- **Validação** compartilha a fila com as demais receitas de validação e os comandos reconhecidos do Claude. Abra **Fila** ou pressione **Ctrl+Alt+U** para acompanhar as execuções e as esperas. Com a fila vazia, use **Abrir receitas** para escolher uma validação do projeto. Em **Validações simultâneas**, ajuste de 1 a 8 vagas e clique em **Aplicar**. O valor inicial é 1 e a configuração vale entre projetos. Aumentar o limite libera vagas para as esperas. Ao reduzir o limite, as execuções em andamento terminam e a fila volta a admitir comandos quando houver espaço. **Cancelar espera** devolve o controle ao agente.
- **Servidor local** roda fora da fila. Se você informar a porta esperada, o Clodagy verifica se ela já está ocupada antes de iniciar. Com o servidor em execução, abra **Portas locais**, escolha uma porta do processo, confira o protocolo e salve a URL para habilitar o preview da tarefa.

![Fila com duas receitas em execução e uma aguardando](docs/chat/fase-4/fila.png)

Enquanto a **Fila** estiver aberta, as execuções acompanhadas mostram CPU e memória do comando e de seus filhos. 100% de CPU equivale a um núcleo. A memória proporcional (PSS) divide as páginas compartilhadas entre os processos. Quando o Linux fornece apenas a memória residente (RSS), a tela identifica essa medida. Processos muito breves podem terminar entre amostras.

## Comparar duas tentativas

Em um projeto Git, abra **Comparar → Nova comparação**. Escreva o objetivo comum, escolha dois perfis locais diferentes e confira o comando de validação. Se faltar algo, a tela indica o motivo ao lado de **Criar e iniciar A**. Se a consulta ao Git falhar, corrija o problema e use **Consultar base novamente** para manter o rascunho. **Criar e iniciar A** fixa o commit de partida e abre a primeira tarefa em uma worktree própria. **Iniciar B…** pede confirmação do consumo do segundo perfil. B recebe o mesmo objetivo e parte do commit registrado, inclusive se a branch original tiver avançado.

Use **Validar** em uma tentativa ou valide as duas pela fila. Depois de obter uma vaga, o executor registra o estado do checkout e inicia o comando. A tela mostra o código de saída, os tempos de espera e execução, a duração da última resposta e a indicação de custo do perfil. Quando faltam dados de cobrança, o campo mostra **Indisponível**. Em **Comparar arquivo**, escolha um caminho para ver as alterações em cada pasta. Uma nova leitura avisa se os arquivos mudaram desde o início da validação. Após reabrir, a comparação recupera o resultado que o executor gravou localmente. Nas janelas estreitas, alterne entre **Tentativa A** e **Tentativa B**. **Selecionar tentativa** registra sua preferência no projeto. Na tentativa selecionada, **Integrar branch…** abre a revisão dos commits antes de qualquer alteração no destino.

![Comparação das alterações de A e B no mesmo arquivo](docs/chat/fase-3/comparar.png)

Captura do ensaio com duas CLIs de teste no mesmo repositório temporário.

## Checkpoints e integração local

Abra **··· → Histórico Git e checkpoints** na conversa ou pressione **Ctrl+Alt+Z** na tarefa. Use **Criar checkpoint** antes de editar. Cada registro pertence à tarefa e à worktree em que foi criado. Confira a raiz exibida, inclusive quando o projeto é uma subpasta. **Revisar** compara o estado atual dos arquivos com o checkpoint. Confira a lista e o diff, marque a confirmação e clique em **Restaurar arquivos**. O Clodagy guarda uma cópia **Antes da restauração** para desfazer a operação.

Na revisão de **Equipes**, abra **Checkpoints** para conferir quais etapas terão uma cópia antes do envio à CLI. Em projetos Git, papéis como Implementação, Dev e Desenvolvimento vêm marcados. Etapas com worktree própria também vêm marcadas. Para funções com outros nomes, selecione cada etapa desejada. A escolha vale para a rodada. Em correções e retomadas, revise a opção junto ao papel. Conversas individuais mantêm o comando manual.

Se a cópia falhar, a etapa é interrompida antes de chamar a CLI. Se a versão ou a branch mudar entre a captura e a conferência do envio, a etapa é bloqueada. As demais etapas independentes podem continuar. Em **Fluxo**, selecione uma etapa e use **Ver checkpoint** para consultar ou restaurar. Numa pasta compartilhada, a cópia inclui o trabalho dos demais agentes naquele instante. Revise sempre o diff antes de restaurar.

- Os checkpoints cobrem os arquivos rastreados em toda a árvore de trabalho. Os arquivos idênticos ao índice usam os objetos locais do Git. O limite de 64 MiB se aplica ao conteúdo copiado, inclusive edições locais e destinos de links. [Limites e restauração](docs/VALIDACAO-0.64.3.md). Mensagens, arquivos não rastreados, índice e commits ficam como estão. A operação exige um commit inicial e nomes UTF-8. Índice em conflito, submódulos e checkout esparso podem bloqueá-la.
- Os dados ficam em `clodagy-checkpoints/<tarefa>` dentro do diretório administrativo Git da worktree. As cópias podem conter informações sensíveis, ocupam espaço local e não têm expiração automática. A remoção da worktree pode excluir as cópias associadas.
- Mudanças de branch, commit ou índice invalidam o checkpoint. Se os arquivos mudarem após a prévia, revise novamente. Conclua as execuções e feche os terminais ativos na pasta antes de gravar.

Para integrar uma tarefa com worktree própria, faça os commits desejados na origem e deixe ambas as árvores limpas. Abra **Integrar branch** e confira a branch de destino atualmente aberta no projeto, os commits e o diff. Marque a confirmação e clique em **Integrar localmente**. O Clodagy revalida a prévia, avança a branch diretamente quando possível ou cria um commit local com dois pais se o Git conseguir simular a união sem conflitos. Em caso de conflito, resolva pelo Git no terminal. Não há push, exclusão da origem ou execução de hooks do repositório. Use o terminal quando o projeto exigir hooks, filtros ou drivers personalizados.

## Executar uma equipe

Abra **Equipes** com **Ctrl+Alt+E**. Ao abrir uma sala existente pela primeira vez na sessão, o **Resumo** mostra os papéis, as últimas mensagens e a decisão que precisa de atenção. **Revisar pedido** leva à solicitação do agente para você conferir o comando, a pasta e as opções. **Abrir quadro** mostra os cartões e seus bloqueios. Uma sala nova começa em **Conversa**. Ao alternar entre salas pela lateral, o Clodagy retoma a última aba visitada em cada uma até você fechar o aplicativo.

Use a lateral da sala para alternar entre **Conversa**, **Quadro**, **Fluxo**, **Atividade**, **Histórico**, **Pessoas**, **Mensagens** e **Agentes**. A navegação permanece na lateral mesmo ao maximizar a janela. Quando ela não cabe, use **Sala e abas…**. Para localizar outras salas, use **Visão geral**. Em **Quadro**, **Fluxo** e **Decisões**, abra **Ações da sala** para gerenciar a equipe ou mostrar o **Painel da rodada**.

O botão **Decisões** no cabeçalho mostra quantos itens precisam de atenção na sala. Selecione um item da fila para examinar os detalhes. A prévia de uma revisão Git mostra as evidências e as alterações antes da confirmação da integração local. Abrir a fila não libera uma etapa nem aprova uma mudança.

Clique em **Visão geral**, ao lado de **Conversas**, para localizar salas e fluxos sem sair de Equipes. Filtre por projeto, busque pelo nome ou digite o identificador com `#`, como `#5`. Os filtros **Precisam de atenção**, **Em andamento**, **Com mensagens novas** e **Com cartões** contam salas e fluxos. Um mesmo item pode aparecer em mais de um filtro.

**Finalizar equipe** fica ao lado das ações de cada fluxo e sala. Confira a lista de tarefas e confirme para tirar a equipe da lateral e mover as tarefas abertas indicadas para **Finalizadas**. Uma rodada **Concluída** ou uma sala **Arquivada** ainda pode ter tarefas de agentes em aberto. Aguarde o fim das execuções e resolva eventuais decisões ou mensagens na fila antes de finalizar.

Use **Em aberto** ou **Finalizadas** para separar as equipes. Em **Finalizadas**, abra o histórico ou clique em **Reabrir equipe** para voltar à conversa. A tarefa principal e as tarefas encerradas em conjunto voltam a ficar disponíveis. As tarefas de agentes que já estavam finalizadas individualmente continuam assim. [Veja como finalizar e reabrir uma equipe](docs/VALIDACAO-0.60.3.md).

**Revisar plano** e **Revisar etapa** abrem a revisão correspondente. A decisão continua na tela de destino. Consultar a lista mantém as mensagens não lidas. **Mensagens** abre a caixa de entrada da sala e marca as recebidas como lidas. **Voltar** e **Esc** retornam à tela anterior.

[Visão geral de Equipes](docs/chat/finalizar-0.60.3/equipes.png) · [Exemplo com plano pendente](docs/chat/consolidacao-0.60/plano-escuro.png)

![Conversa de uma execução salva do seu-bugnaldo, com agentes e andamento da rodada](docs/chat/equipes-unificadas/execucao.png)

Uma execução de projeto concluída abre em **Conversa**. Em **Fluxo** você encontra o diagrama, as etapas do `SKILL.md` e as decisões pendentes. **Atividade** acompanha os agentes e **Histórico** mostra as rodadas anteriores. Para continuar, escreva no campo **Continue a conversa…** e clique em **Enviar** ou pressione **Ctrl+Enter**. No **seu-bugnaldo · Fluxo completo**, a mensagem vai para a sessão do orquestrador da skill. Quando houver várias etapas concluídas, confira o destinatário ao lado de **Enviar**.

Use **Copiar** no cabeçalho de uma mensagem para copiar o texto completo em Markdown. No campo de resposta, **Ctrl+C** copia a seleção e **Ctrl+V** ou **Colar** insere texto, links ou capturas de tela. Em conversas locais, confira a miniatura e use **×** para remover o anexo antes de enviar. Em SSH, a continuação aceita apenas texto.

**Modelo** e **Esforço** usam as opções do perfil da etapa. As escolhas ficam salvas na mesma conversa e valem também ao abri-la em Tarefas. Enquanto o agente responde, você pode preparar o próximo rascunho. Os seletores e o envio ficam disponíveis ao terminar a resposta. [Veja o editor e os testes da versão 0.56.1](docs/VALIDACAO-0.56.1.md).

Enquanto o agente responde a uma continuação, a conversa mostra **Respondendo**. Nos fluxos de uma skill, os avisos de etapa com explicações aparecem como **Etapa 2 concluída** ou **Etapa 3 iniciada**, com a observação do orquestrador. Os avisos isolados atualizam **Fluxo**. [Veja o andamento durante a resposta e após reabrir](docs/VALIDACAO-0.54.1.md).

Para iniciar outro fluxo, clique em **+ Nova execução** e revise o novo objetivo. [Veja como continuar na conversa atual](docs/VALIDACAO-0.53.1.md).

Em **Quadro**, abra uma sala do projeto ou use **Criar sala com quadro**. A execução anterior continua na lateral. Em **seu-bugnaldo · Fluxo completo**, **Preparar rodada** abre a revisão de um cartão para a skill. Os lotes de **Autonomia** exigem uma equipe com papéis independentes. **Pelo celular** abre as preferências de acesso remoto. [Veja as telas e os testes da versão 0.53.0](docs/VALIDACAO-0.53.0.md).

Para começar sem uma execução, escolha **Chat de equipe** ou **Executar fluxo**, com uma pasta de projeto ou **Sem projeto**. Na Biblioteca, essas ações aparecem como **Chat** e **Executar**. Use **Biblioteca** para editar, importar e salvar equipes reutilizáveis. Se já estiver em uma conversa, use **+ Nova conversa** para abrir uma conversa independente com o orquestrador.

### Executar etapas em outras máquinas por SSH

Em **Equipes → Máquinas**, informe o host ou alias e a pasta remota. Escolha o agente e preencha os caminhos opcionais quando necessário. **Salvar destino** cadastra a configuração no projeto. **Testar conexão** verifica o acesso por SSH. O Clodagy organiza a rodada no computador em que você abriu o aplicativo. Você pode, por exemplo, deixar a pesquisa no notebook e a revisão no desktop.

1. Configure o acesso pelo OpenSSH no computador do Clodagy. Use um host já conhecido e autenticação sem pedido interativo de senha. Configure usuário, chave e porta em `~/.ssh/config`. O Clodagy exige a verificação da chave do host.
2. No destino, prepare a cópia do projeto e autentique o Codex CLI ou Claude Code. Use um shell compatível com POSIX, sem mensagens na saída padrão. A etapa precisa de um perfil local da mesma família para selecionar o protocolo. O destino usa a própria configuração e credenciais.
3. Informe o alias, a pasta absoluta do projeto e a CLI. Se o shell remoto não localizar `codex` ou `claude`, informe o caminho absoluto do executável. Para executar uma skill, também informe o caminho absoluto do `SKILL.md` correspondente no destino. **Testar conexão** verifica acesso, pasta, executável e arquivo da skill sem iniciar uma conversa.
4. Clique em **Salvar destino**. Na revisão de uma execução ou rodada, escolha a máquina de cada etapa e confirme o envio. Toda nova rodada começa com **Neste computador**. A autorização vale para a rodada revisada. A conversa da etapa continua vinculada ao destino original mesmo após reabrir o Clodagy.

O pedido, as instruções, as referências escolhidas e os resultados compartilhados chegam à CLI remota pela conexão SSH. Confira o conteúdo e as permissões antes do envio. Por padrão, a CLI usa a pasta cadastrada no destino. O envio de arquivos é opcional e depende da revisão descrita abaixo. O acesso às CLIs continua configurado em cada computador.

Nesta versão, use SSH em rodadas manuais pelo desktop, sem worktrees gerenciadas, parecer obrigatório, receitas, continuidade de papéis, apoio entre agentes ou quadro compartilhado. Os checkpoints automáticos só se aplicam às etapas locais. Uma falha de conexão não dispara outra execução local. Confira o estado do destino antes de repetir o trabalho. [Telas e testes da versão 0.55.0](docs/VALIDACAO-0.55.0.md).

### Sincronizar alterações Git por etapa

A partir da 0.56.0, **Sincronizar Git** permite ao agente trabalhar com as alterações locais sem modificar a pasta cadastrada no destino. O Clodagy prepara uma cópia Git separada para cada etapa marcada. O envio acontece quando a etapa inicia. A volta depende da sua revisão.

1. Abra a raiz de um projeto Git com pelo menos um commit. A pasta do destino precisa conter esse commit e permitir criar uma pasta vizinha. O Clodagy usa o Git das duas máquinas e não faz `push` nem `fetch` para aproximar as versões.
2. Na revisão da execução ou da rodada, escolha a máquina e marque **Sincronizar Git** na etapa. Confira a base, os arquivos e as linhas alteradas. Use **Atualizar prévia** se editar algo antes da confirmação.
3. Autorize o envio e inicie a equipe. As mudanças rastreadas pelo Git são aplicadas na cópia remota. O Clodagy confere a base e o conteúdo local novamente antes de enviar. Uma divergência interrompe a etapa.
4. Para trazer o resultado, abra **Arquivos da etapa** na conversa do fluxo ou **Equipes → Máquinas → Revisar arquivos** na sala. Clique em **Consultar mudanças por SSH**. Verifique as diferenças e escolha **Aplicar ao projeto local**. Fechar a prévia mantém os arquivos locais como estavam.

**O que entra no envio e no retorno** — O patch inclui alterações, exclusões e arquivos novos que entraram no Git com `git add` ou um commit. Os arquivos sem rastreamento e os submódulos ficam de fora. Confira se há segredos nos arquivos rastreados. Cada patch pode ter até 4 MiB. A revisão de binários mostra o arquivo e os dados do patch, sem prévia gráfica.

**Preservação do trabalho** — O retorno compara a cópia com o estado enviado. Só os bytes revisados são aplicados localmente. O índice e os commits locais permanecem intactos. Se a base ou as mudanças locais divergirem do envio, ou um arquivo novo já existir, a aplicação é bloqueada. Para sincronizar uma nova base depois de aplicar, inicie outra execução.

**Continuação** — Ao reabrir a conversa, o agente usa a mesma pasta `.clodagy-…` no destino. Ela permanece lá para preservar o trabalho e compartilha objetos Git com o repositório remoto de origem. Não remova essas pastas enquanto a conversa depender delas. As cópias isolam os arquivos do projeto, sem restringir as permissões da conta SSH. [Veja as telas e os testes da versão 0.56.0](docs/VALIDACAO-0.56.0.md).

### Mensagens entre salas e Telegram

Entre em uma conversa de equipe e abra **Mensagens** na lateral da sala. Se só houver uma sala ativa no projeto, **Nova conversa de equipe** abre a criação da segunda sala. A aba pertence à sala. Se estiver em um fluxo avulso do projeto, abra uma sala pela lateral.

Em **Salas**, selecione outra sala ativa do mesmo projeto, escreva até 2.000 caracteres e clique em **Enviar mensagem**. A mensagem aparece nas duas caixas. A sala de destino indica novas mensagens na lateral. Abra **Mensagens → Salas** para lê-las e use **Responder** para selecionar a origem. Cada destino tem seu próprio rascunho durante a edição. [Veja a mensagem recebida](docs/chat/mensagens/recebida.png).

Uma mensagem permanece na caixa de correspondência. Mesmo com `@todos`, ela não inicia uma rodada, não vai para a CLI e não aparece nos comentários de convidados. Salas sem projeto precisam de um projeto em comum para trocar mensagens.

#### Telegram opcional

1. Crie um bot dedicado a uma única sala com o [BotFather](https://t.me/BotFather). O Clodagy usa o `curl` do sistema e os certificados HTTPS do Linux. A consulta percorre a fila do bot, inclusive atualizações que serão ignoradas. Evite usar um bot que já atende outro aplicativo ou webhook.
2. Abra **Mensagens → Telegram**, cole o token no campo protegido e clique em **Verificar bot**. O token fica em memória. Não o envie na conversa.
3. Clique em **Copiar link de vínculo**. Abra o link na sua conta do Telegram e toque em **Iniciar**. Volte ao Clodagy e clique em **Verificar vínculo**. O link expira em cinco minutos. Mantenha-o em sigilo, pois a primeira conversa privada que apresentar o código correto será vinculada. [Veja a tela de vínculo](docs/chat/mensagens/vincular.png).
4. Clique em **Buscar mensagens** para consultar novos textos da conversa vinculada. A busca é manual, em lotes de até 20 atualizações. Para responder, escreva até 4.000 caracteres, clique em **Revisar envio**, confira o destinatário e use **Confirmar envio**. Só o texto confirmado segue para o Telegram. [Veja a revisão](docs/chat/mensagens/revisar.png).

**Desconectar** remove o token da sessão. Ao reabrir o Clodagy, o histórico local e o vínculo permanecem. Informe o token do mesmo bot para **Reconectar bot**. Para trocar de conta, use **Desvincular** e confirme. O histórico anterior permanece no computador. O aplicativo não encaminha automaticamente as conversas da equipe nem aceita comandos ou aprovações pelo Telegram.

[Capturas, limites e testes da versão 0.58.0](docs/VALIDACAO-0.58.0.md)

### Convidar pessoas para uma sala ou execução

Em **Equipes**, escolha a sala ou o fluxo do projeto e abra **Pessoas**, ao lado de **Quadro**. Você pode escrever um comentário antes de abrir o acesso. Todos os convidados da sala poderão ler os comentários já salvos.

1. Clique em **Ativar acesso remoto** se o painel estiver desligado. Para outro dispositivo, confira se aparece **Link privado pelo Tailscale**. O link local só funciona no próprio computador.
2. Informe o nome, escolha **15 min**, **1 h** ou **8 h** e selecione **Somente leitura** ou **Pode comentar**.
3. Use **Criar e copiar convite** e envie esse link apenas ao destinatário. Guarde o link pessoal de **Preferências** para seu próprio uso. Quem receber uma cópia do convite entra com o mesmo nome e as mesmas permissões.
4. Em **Convites ativos**, marque ou desmarque **Permitir comentários** ou clique em **Revogar**. O Clodagy verifica a permissão a cada pedido.

![Aba Pessoas com dois convidados e comentários](docs/chat/colaboracao/pessoas.png)

Os convidados veem o título, as etapas, o andamento e os comentários. Os pedidos, respostas das CLIs, arquivos, decisões e demais salas ficam privados. **Comentar** escreve para as pessoas. Para falar com o agente, use **Conversa**.

No chat de equipe, o convite acompanha as próximas rodadas da mesma sala até expirar. No fluxo de projeto, vale só para a execução aberta. Ao iniciar outra, os comentários anteriores ficam no **Histórico**. Fechar o Clodagy ou desligar o acesso remoto encerra todos os convites, inclusive se o computador tiver um link pessoal fixo. [Telas de convidados, limites e testes da 0.54.0](docs/VALIDACAO-0.54.0.md).

### Editor visual de equipes

Em **Equipes → Biblioteca**, crie ou abra uma equipe e selecione **Editor visual**. Você pode voltar ao **Formulário** com o mesmo rascunho. Use **Salvar** para guardar as etapas, ligações e posições dos cartões. No menu **Mais** do cabeçalho, **Compartilhar equipe…** abre a prévia de exportação e a leitura de um JSON. Conversas já criadas mantêm a configuração que receberam ao iniciar.

![Editor com Implementação ligada a Revisão e Testes, que convergem em Entrega](docs/chat/editor/diagrama.png)

1. Clique em **+ Adicionar etapa** para adicionar um agente independente. Selecione o cartão para editar o papel, a CLI local, o modelo, as instruções e os requisitos de parecer ou liberação. Cada equipe aceita até oito etapas.
2. Arraste a saída à direita do cartão de origem até o cartão que depende dele. Também dá para clicar na saída e depois no destino. **Esc** cancela a ligação em andamento. Para desfazer uma ligação existente, clique na linha ou use **Editar ligações**.
3. Arraste os cartões para mudar o desenho. No menu **Organização**, use **Organizar por dependências** para redistribuir as etapas ou **Enquadrar o fluxo** para ver todo o diagrama. Arraste o fundo para navegar e use **−** ou **+** para mudar o zoom. O enquadramento é temporário.
4. Use **Desfazer** e **Refazer** para testar mudanças. Fora dos campos de texto, os atalhos são **Ctrl+Z** e **Ctrl+Shift+Z**. Antes de remover uma etapa, desconecte os cartões que dependem dela.

As setas definem a ordem de execução. Por exemplo, ligue **Implementação** a **Revisão** e a **Testes**, depois ligue ambas a **Entrega**. A entrega aguardará as duas etapas mesmo que você mova seu cartão para a esquerda. Uma nova ligação pode renumerar as etapas. O editor recusa ciclos e ligações duplicadas. Editar o desenho não inicia as CLIs.

### Compartilhar equipes por arquivo

Em **Equipes → Biblioteca → Mais → Compartilhar equipe…**, escolha **Exportar JSON** ou **Importar JSON**. A troca usa arquivos locais de até 2 MiB no formato `clodagy-team`, versão 1.

- Para exportar, confira a prévia do modelo atual, indique um caminho com extensão `.json`, marque a confirmação e clique em **Gravar arquivo**. Escolha um nome novo. A exportação não sobrescreve arquivos existentes.
- Para importar, informe o caminho e clique em **Ler arquivo**. Revise as instruções e associe as etapas aos perfis disponíveis no computador. **Salvar cópia local** cria outra equipe, numerada em caso de nome repetido. Nenhuma etapa é executada durante a importação.

O arquivo inclui o diagrama, os papéis, as instruções, as dependências, as regras, os parâmetros e as sugestões de perfil e modelo. Se você trocar a família de CLI na importação, o modelo e o esforço voltam ao padrão do novo perfil. O caminho da skill, a configuração da CLI, o histórico, os agendamentos e suas autorizações não são exportados. **Revise os campos de texto antes de compartilhar**, pois eles podem conter dados internos, caminhos ou segredos que você escreveu nas instruções.

![Escolha dos perfis locais de uma equipe importada](docs/chat/rotinas/importar.png)

### Chat de equipe

**+ Nova conversa** começa com **Orquestrador** selecionado. Escreva o pedido sem menção. Se estiver vendo um subagente, clique em **Orquestrador** na lateral para voltar ao campo de mensagem da mesma sala. Se você tinha selecionado um papel ou `@todos`, o texto do pedido é mantido e a menção é retirada. [Veja a conversa e a confirmação](docs/VALIDACAO-0.60.4.md).

No primeiro pedido da sala, inclusive antes de revisar o envio, use **Ctrl+C** para copiar a seleção e **Ctrl+V** ou **Colar** para inserir texto ou um link. Para substituir um trecho, selecione-o antes de colar. O botão direito sobre a seleção abre **Copiar seleção** e **Colar**. Sem seleção, **Copiar texto** copia o rascunho inteiro. **Ctrl+Z** desfaz a edição. [Veja o exemplo com destinatário e duas linhas](docs/VALIDACAO-0.60.1.md).

Escolha a equipe, dê um nome à conversa, selecione a pasta e indique o perfil local do orquestrador. Em **Papéis da equipe**, selecione uma etapa para conferir o perfil e as dependências. **Criar conversa** guarda uma cópia da configuração da equipe. Alterar a equipe na biblioteca depois disso não muda as conversas existentes. Sem projeto, a conversa ganha uma pasta própria. **Vincular projeto…** permite mover a conversa e suas subtarefas após encerrar a rodada. Os arquivos da pasta anterior ficam onde estavam.

| O que escrever | O que acontece |
|---|---|
| `Confira o cadastro e distribua o trabalho.` | A CLI do orquestrador responde ou propõe uma rodada com os papéis necessários. |
| `@todos Confira o cadastro e valide a entrega.` | A prévia usa todas as etapas e dependências da equipe. |
| `@Revisão Confira a correção no cadastro.` | A prévia inclui só esse papel, com a liberação configurada. Use o número, como `@2`, se houver nomes semelhantes. |

Use **Ctrl+Enter** para enviar. A primeira autorização de pasta do Claude Code exige clicar no botão de confirmação. Em uma equipe de papéis, um pedido sem menção já envia uma mensagem à CLI do orquestrador, que utiliza as permissões e a cota do perfil local. Uma menção válida permite preparar a rodada diretamente. Em ambos os casos confira a pasta, o objetivo, os perfis e as instruções antes de escolher **Iniciar rodada**.

**Fluxo completo de uma skill local.** O perfil da skill já vem selecionado. Se você escolher outro perfil ao criar a conversa, a cópia da sala usará o modelo e o esforço padrão desse perfil. Na sala vazia, clique em **Revisar pedido** e confira o número da conversa, o perfil e a pasta antes de iniciar a rodada. A primeira execução local compatível usa a própria tarefa da sala. Depois, escreva em **Continue a conversa…** e use **Revisar resposta**. Na revisão, confira **Continuar na conversa #…** e confirme em **Continuar conversa** ou **Confiar e continuar**. Com a última etapa concluída e compatível, a sala usa a mesma tarefa e o histórico do orquestrador, inclusive com `@Orquestração pela skill`. Cada pedido continua registrado como uma rodada. Para começar outro assunto em uma sessão separada, desmarque a continuação. **Abrir orquestrador** abre a tarefa da skill em Tarefas.

Se a versão anterior separou os pedidos da sala, na primeira retomada use **Conferir trechos** e marque **Incluir trechos de conversas anteriores desta sala** se quiser enviar essas referências. As conversas originais permanecem separadas. [Veja a revisão e os limites da recuperação](docs/VALIDACAO-0.60.2.md).

![Mensagens da equipe com respostas de implementação, revisão e síntese](docs/chat/equipes-conversa/resultado.png)

- **Conversa** reúne as mensagens e as respostas dos papéis. Use **Abrir conversa** para examinar o turno de um agente e **Abrir orquestrador** para consultar a sessão principal.
- **Fluxo** mostra as dependências da rodada e permite liberar etapas. Selecione uma etapa para ver sua tarefa, situação ou resposta. **Cancelar pendentes** preserva as que já começaram.
- **Histórico** reúne as rodadas anteriores da sala.
- **Quadro** organiza os cartões da sala e permite revisar o trabalho antes de iniciar.
- **Atividade** mostra o tempo, trechos da resposta em andamento e as operações que a CLI informou na sessão. A lista não atribui as mudanças da pasta compartilhada a agentes individuais. Para interromper um agente ativo, selecione-o e confirme a interrupção.

O compartilhamento entre dependências e a síntese são opcionais. A revisão independente continua sem receber as respostas de outros agentes. Se você pedir uma síntese e todas as etapas terminarem com sucesso, o orquestrador recebe trechos de até 2 KiB por resultado em um turno extra. O chat mantém a sessão do orquestrador. Em equipes com papéis, cada rodada cria por padrão novas conversas para os papéis acionados. Para pedir uma correção, escreva outra mensagem e confira a nova distribuição.

Use **Conversas** na lateral para trocar de chat, inclusive entre projetos. Cada chat mantém seu rascunho, a rodada mais recente e até 160 mensagens, limitadas a 384 KiB de texto no conjunto. Após reiniciar, o histórico continua disponível e planos ou etapas pendentes ficam interrompidos. Em **Fluxo**, use **Retomar rodada** para revisar o trabalho incompleto da última execução. Se um plano ainda não tinha sido confirmado, faça um novo pedido.

Na conversa da sala, no fluxo de projeto e nas conversas do orquestrador e dos papéis da equipe, use **Anteriores** e **Mais recentes** para consultar o histórico salvo em páginas de até 32 mensagens. Se uma resposta chegar enquanto você lê uma página anterior, o texto em leitura continua no lugar. O contador mostra o intervalo exibido e o total disponível.

### Ler a conversa de um subagente

Em **Equipes → Conversa**, selecione o papel na lateral **Agentes**. O seletor acima das mensagens permite alternar entre as execuções do mesmo papel. A conversa usa a altura livre da janela. Relatórios abrem expandidos, com títulos, listas, links e tabelas. **Copiar** inclui o texto completo disponível, mesmo com a mensagem recolhida. Para voltar à conversa principal, use **Voltar ao grupo**.

[Exemplos nos temas claro e escuro](docs/VALIDACAO-0.59.1.md)

### Quadro da sala e conversas por papel

Em **Equipes → Chat de equipe**, abra uma sala e escolha **Quadro**. Cada sala guarda até 48 cartões. Use **+ Novo cartão** para registrar um título de até 120 caracteres, detalhes de até 1.200 caracteres e, se quiser, um responsável. Arraste o título para mudar de coluna ou abra o menu **•••** para mover, editar ou excluir o cartão. Com **Arraste automático**, mover de **A fazer** ou **Bloqueado** para **Em andamento** solicita a execução e pode consumir cota. O menu segue a mesma regra. O seletor de arraste permite pedir confirmação a cada cartão ou usar o modo manual para só mudar a coluna. A preferência vale por sala.

O **Quadro** organiza o trabalho em **A fazer**, **Em andamento**, **Sua decisão** e **Concluído**. Em **Sua decisão**, confira a indicação de bloqueio ou revisão em cada cartão. Arrastar um cartão para essa coluna registra um **bloqueio**. A revisão depende da validação da entrega. Para resolver um pedido, abra **Decisões**.

Abra **Filtros** para buscar e ajustar os detalhes. O botão indica quando há filtros ativos, mesmo com o painel recolhido. A faixa de agentes abaixo do quadro mostra o estado da rodada.

Busque por título, detalhes, etiqueta ou número local, como `#12`. Combine a busca com o filtro de responsável e marque **Compacto** para ocultar detalhes e etiquetas. Em janelas estreitas, role o quadro na horizontal.

Com filtros ativos, **Autonomia** e **Lote com validação** só oferecem os cartões aptos que aparecem em **A fazer**. Confira os números na prévia antes de iniciar. Os filtros não limitam os dados enviados pela opção **Compartilhar quadro**.

Nas salas de skill, abra o seletor de arraste para escolher a estratégia de execução e o limite de até três orquestradores. Arraste vários cartões para **Em andamento**. Cada um usa uma sessão independente. A fila inicia o próximo pedido apto quando surgir uma vaga. No cartão, **Depende de** aguarda a conclusão dos números locais indicados. **Áreas** evita execuções simultâneas no mesmo recurso em modo inteligente. Sem Git, a fila roda um por vez. Fechar o aplicativo cancela os pedidos em espera. [Exemplo com três sessões e dois cartões na fila](docs/chat/quadro/fila-inteligente.png).

Em **seu-bugnaldo · Fluxo completo**, abra o seletor de arraste e escolha **Perfil e modelo do orquestrador…** para configurar o modelo e o esforço das próximas execuções nesta sala. Use **Consultar CLI** para carregar as opções disponíveis. Para abrir uma exceção, clique em [**••• → Modelo do cartão…**](docs/chat/quadro/modelo-cartao.png). O cartão tem prioridade sobre o quadro e o quadro sobre a configuração original da sala. [Veja os seletores e como desfazer uma escolha](docs/VALIDACAO-0.63.0.md).

Cada arraste que inicia uma execução abre uma nova sessão da skill. O Claude Code pode pedir [autorização para a pasta e as worktrees da sala](docs/chat/quadro/confiar.png) uma vez por sessão. O quadro inclui o link das issues importadas. Para quadros GitLab compartilhados, a etiqueta de projeto identifica o perfil do Seu-Bugnaldo e o remoto de código esperado. [Como a origem é verificada](docs/VALIDACAO-0.64.2.md#como-o-clodagy-escolhe-o-projeto). Nas demais equipes, usa o responsável, os pré-requisitos e as verificações da entrega. [Passo a passo e exemplos](docs/VALIDACAO-0.64.2.md#fazer-um-primeiro-teste-com-seu-bugnaldo).

Com Git, a automação usa uma worktree do último commit. O agente pode receber uma tentativa de correção após reprovação. Abra **Ver bloqueio** para investigar uma pendência. Em **Sua decisão**, abra o cartão em revisão e confira as evidências antes de integrar localmente ou aprovar um relatório. **Sem Git**, a equipe trabalha diretamente na pasta da sala e as alterações podem ocorrer antes da revisão.

![Decisões com os testes e a prévia Git de uma correção na busca de clientes](docs/layout-2027/trilha/decisoes.png)

Para a rodada manual, use as opções a seguir.

![Quadro com quatro colunas e cartões de revisão e bloqueio em Sua decisão](docs/layout-2027/trilha/quadro.png)

1. Escolha um responsável e clique em **Preparar rodada**. O título, os detalhes e o link de origem disponível formam o objetivo da rodada. A prévia inclui os pré-requisitos do papel e conserva as liberações da equipe. Descartar o plano mantém seu rascunho e os cartões.
2. Para dar aos agentes informações sobre os demais cartões, marque **Compartilhar quadro**. Veja os destinatários e o conteúdo em **Conferir dados do quadro**. Essa opção começa desmarcada a cada rodada. As etapas elegíveis e os apoios autorizados recebem até 8 KiB de dados, com indicação de cartões omitidos.
3. Para voltar a falar com o mesmo agente em outro pedido, marque **Continuar conversas por papel**. Clique em **Iniciar rodada** para confirmar. A sala guarda essa preferência e vincula as conversas elegíveis concluídas com sucesso.
4. Acompanhe o cartão em **Em andamento**. Ele fica protegido contra edição durante a execução. Ao terminar, passa para **Concluído** ou **Bloqueado**. Se o aplicativo fechar no meio do trabalho, confira a interrupção ao reabrir. Use **Abrir conversa** para consultar a tarefa vinculada. Para refazer um cartão concluído, mova-o para outra coluna.

No próximo pedido, por exemplo `@Triagem Confira também o protocolo 48`, confira **Retomar Triagem** na prévia. Desmarque essa opção para começar uma conversa nova apenas nesse papel. Para remover um vínculo, abra o agente e escolha **Desvincular conversa**. Desmarcar **Continuar conversas por papel** e iniciar uma rodada elegível remove os vínculos da sala e mantém o histórico.

**Contexto anterior permanece na conversa retomada.** Desligar o compartilhamento impede o envio de uma nova cópia do quadro. Para deixar de usar informações compartilhadas antes, comece uma conversa nova. Mudanças de perfil, pasta ou histórico podem impedir a retomada. Revisões independentes e etapas com liberação ou parecer ficam fora da continuidade. O fluxo completo de uma skill local tem uma opção própria para retomar o orquestrador. As consultas de apoio usam conversas separadas.

[Ver a prévia, a retomada e os testes de interrupção](docs/VALIDACAO-0.50.0.md)

#### Importar issues

Em **Equipes → Quadro → Importar issues**, cole o link HTTPS de uma issue do GitHub ou do GitLab. Para consultar uma lista, escolha **Do repositório**, selecione a plataforma e informe o endereço HTTPS do projeto. A consulta mostra até 30 issues abertas e aceita filtro por etiquetas.

No GitLab, você também pode colar o link de um quadro do projeto. A consulta usa o projeto e o responsável indicado no endereço, junto com as etiquetas preenchidas no formulário.

Selecione as issues na prévia e confirme para criar cartões em **A fazer**. Os cartões guardam o link de origem, as etiquetas e o texto que cabe nos campos do quadro. Uma issue que já está na sala aparece como importada. O quadro pode reunir issues dos dois serviços.

A consulta usa a sessão local do `gh` ou do `glab` e respeita o acesso dessa conta. Os movimentos e edições dos cartões ficam no Clodagy. Para alterar a issue remota, abra o link de origem.

### Autonomia supervisionada

Em **Equipes → Chat de equipe → Quadro → Autonomia**, você pode autorizar um lote de cartões para a sala. O Clodagy executa os cartões em ordem, um por vez. A autorização começa com uma prévia no computador. Você também pode [acompanhar e parar o lote pelo celular](#decisões-de-equipe-pelo-celular).

1. Confira a pasta, as regras da equipe e os cartões em **A fazer**. Os primeiros três cartões aptos vêm marcados, respeitando o limite da equipe. Você pode selecionar até oito, ou menos se **Consumo e limites → Rodadas por execução** indicar um teto menor. Use **Marcar todos** ou **Marcar primeiros** para preencher as vagas do lote. Os números no rodapé identificam todos os selecionados.
2. Abra **Revisar cartão** para conferir detalhes, instruções, perfil e modelo. O Clodagy mantém responsáveis já definidos. Para cartões sem dono, ele compara palavras do título e dos detalhes com os nomes dos papéis. Em caso de empate, prefere quem tem menos cartões em aberto e depois a ordem da equipe. Para mudar a sugestão, escolha outro **Papel sugerido**.
3. Defina o **Teto de tokens do lote**. Zero usa a configuração global. Se ambos forem zero, vale apenas o limite de cartões e as demais restrições da equipe. Clique em **Iniciar lote** quando estiver de acordo. Se o Claude Code precisar de acesso à pasta, confira o aviso de autorização antes de prosseguir.
4. Acompanhe o cartão atual e o consumo no quadro. Abra **Próximos cartões** para conferir a fila. Durante a espera, **Cancelar lote** evita o envio. Com um agente em execução, **Parar após este cartão** deixa o turno atual terminar e cancela os próximos. Para interromper o trabalho em curso, use **Atividade**.

![Autonomia com um cartão concluído, o segundo em andamento e o terceiro aguardando](docs/chat/autonomia/fila.png)

Cada cartão começa uma conversa nova na pasta da sala, com as permissões do perfil. Os arquivos alterados nessa pasta ficam visíveis aos cartões seguintes. O lote preserva o rascunho e os vínculos de conversas por papel. Ele não compartilha o quadro com as CLIs, não habilita consultas de apoio e não solicita síntese. Etapas com pré-requisitos, liberação manual, parecer, revisão independente ou execução de skill continuam no fluxo manual.

**O teto é verificado entre envios.** Um turno iniciado pode ultrapassá-lo. Com teto ativo, a falta de contagem de tokens impede o próximo envio. Uma tarifa desconhecida permite continuar quando a CLI informou os tokens. Erro de execução, interrupção ou perda de autorização também encerram o lote. O cartão que começou e falhou fica **Bloqueado**. Os demais conservam seus dados e só recebem um responsável sugerido quando o envio começa.

Ao fechar o aplicativo, a autorização termina. Reabrir mantém o quadro, os avisos e o histórico das rodadas. Para continuar, revise uma nova seleção em **Autonomia**.

[Ver os cenários de execução, parada e limites](docs/VALIDACAO-0.51.0.md)

#### Lote com fluxo completo

Em **Equipes → Quadro → Lote com validação**, escolha os cartões em **A fazer**. A sala precisa apontar para um repositório Git. Para issues importadas, o Clodagy confere se a origem corresponde a um remoto daquele checkout.

Configure a equipe com uma primeira etapa de implementação. As demais precisam depender dela, direta ou indiretamente. Em uma etapa posterior, marque **Exigir parecer**. Na prévia, escolha essa etapa e uma **receita de validação** cadastrada no projeto. Confira comando, pasta, perfis, modelos, commit de partida e teto de tokens. Equipes de skill e com liberação manual continuam disponíveis em **Preparar rodada**.

O Clodagy cria uma worktree própria para cada cartão e executa um cartão por vez. A implementação entrega um commit local limpo. Os demais papéis e a receita conferem essa versão. Uma falha pausa o lote e preserva os cartões restantes. Ao reabrir o aplicativo, o quadro mantém evidências e resultados e o lote precisa de nova confirmação para rodar.

Em **Para revisar**, abra **Ver evidências** ou **Revisar integração**. O Clodagy confere novamente a versão candidata e a base do destino antes da confirmação de integração local. Se a branch de destino avançou, prepare outra rodada a partir da nova base. As issues originais continuam disponíveis pelos links dos cartões.

### Apoio durante a rodada

No chat de equipe, um agente pode consultar um colega e receber a resposta na conversa original. Por exemplo, envie `@Triagem Confira o prazo do cadastro`. Na prévia, abra **Apoio durante a rodada**, confira **Instruções e modelo** e marque **Verificação** e **Pesquisa** se esses papéis estiverem na sua equipe. Selecione **Iniciar rodada**. A escolha vale só para essa rodada e começa desativada.

![Seleção dos dois papéis de apoio na prévia](docs/chat/delegacao/previa.png)

Se Triagem consultar Verificação, Verificação pode consultar Pesquisa. As respostas voltam na ordem inversa. A etapa aguarda o resultado final de Triagem. Use **Abrir conversa** em cada mensagem para acompanhar aquela sessão. Enquanto um agente espera o retorno, o aplicativo bloqueia novos envios à conversa dele.

- Cada participante pode fazer um pedido na cadeia, com até dois níveis de apoio. A cadeia usa uma vaga de execução e pode consumir até cinco turnos de CLI.
- O apoio usa as permissões do próprio perfil na pasta do solicitante. Recebe a pergunta, as instruções do seu papel, o objetivo, as restrições e os critérios de aceite. O retorno inclui até 8 KiB da resposta.
- Só aparecem papéis elegíveis com perfil disponível. Etapas com dependências, liberação, parecer, revisão independente ou execução de skill ficam de fora. O fluxo nativo de subagentes da CLI continua separado.
- O Clodagy confere o consumo informado pela CLI antes de cada novo turno. Uma consulta que atinge o limite, tenta repetir um papel ou pede um papel sem autorização é interrompida. Fechar o aplicativo preserva o histórico e interrompe consultas em andamento.

[Ver exemplos de execução, retorno e interrupção](docs/VALIDACAO-0.49.0.md)

### Fluxo tradicional

**Usar exemplo** prepara uma implementação seguida de revisão e testes em paralelo. Escolha uma etapa para editar a função, o perfil local, o modelo, o esforço e a instrução. Em **Aguardar conclusão com sucesso**, marque as etapas anteriores que precisam terminar antes de iniciar essa etapa.

Em **Objetivo comum**, **Instrução** e nos outros campos do formulário, use **Copiar** para copiar o trecho selecionado ou, sem seleção, todo o campo. **Colar** insere texto ou um link na posição do cursor e substitui uma seleção. Também funcionam o botão direito, `Ctrl+C`, `Ctrl+V` e `Ctrl+Z`. [Veja o formulário e a revisão](docs/VALIDACAO-0.60.5.md).

**Salvar** guarda a configuração para reutilizá-la em outros projetos. Por padrão, o objetivo comum vale para a execução atual. Defina o objetivo e clique em **Revisar execução**. Confira a pasta, as dependências e os perfis. Por padrão, cada agente recebe sua instrução, função e objetivo. A opção **Compartilhar respostas entre etapas dependentes** inclui até 3 KiB da resposta de cada dependência direta, inclusive entre perfis diferentes.

Para reutilizar um fluxo, escolha **Exemplo de pipeline** ou **Editar objetivo reutilizável**. Use parâmetros como `Revisar {{modulo}} para {{publico}}`. Salve a equipe e preencha os campos a cada execução. O modelo conserva os parâmetros. Os valores preenchidos aparecem no objetivo enviado e no histórico local. Evite inserir segredos.

Marque **Exigir liberação** nas etapas que precisam da sua decisão. Quando as dependências terminarem, selecione a etapa e clique em **Liberar etapa**. Outras etapas independentes podem continuar enquanto você revisa. Depois de reiniciar o Clodagy, as etapas pendentes permanecem interrompidas.

**Iniciar equipe** autoriza os envios automáticos das etapas exibidas que dispensam liberação adicional. Cada etapa usa uma conversa independente e pode consumir a cota do perfil. Por padrão, as etapas usam a pasta da conversa principal. Para separar edições, escolha o [modo de execução](#paralelismo-da-equipe) na revisão.

Clique em uma etapa do mapa ou da lista para conferir o agente, as dependências e a última resposta. As setas mostram a ordem de execução. Neste exemplo, revisão e testes podem começar juntos depois da implementação. A entrega precisa dos dois resultados. Enquanto você não escolher outra etapa, o painel prioriza pedidos de decisão, falhas e trabalho em andamento.

![Fluxo de implementação, revisão, testes e entrega com o resultado selecionado](docs/chat/fase-7/equipe.png)

Um clique no ícone de conversa ou dois cliques em uma etapa com subtarefa abrem o chat correspondente. Clique no nome de uma dependência para inspecioná-la. Em janelas estreitas, **Fluxo de execução** expande o mapa e os detalhes aparecem sob a linha selecionada. **Conversa principal** volta à origem. **Nova execução** abre a preparação de uma equipe e exige revisar os envios novamente.

Cada configuração local comporta até 32 equipes de uma a oito etapas. Cada projeto aceita um fluxo tradicional por vez. As conversas de equipe têm rodadas independentes. Uma falha ou interrupção bloqueia as etapas dependentes. **Cancelar pendentes** preserva as que já começaram. Para responder a uma decisão ou interromper um agente, use **Abrir conversa** na etapa correspondente.

O painel mantém a última execução do projeto e os vínculos com as subtarefas. Se você fechar o aplicativo, as etapas que estavam em andamento ou em espera aparecem como interrompidas ao reabrir. Iniciar outra execução exige nova confirmação. As conversas anteriores continuam na lista de tarefas.

### Paralelismo da equipe

Na revisão da rodada do **Chat de equipe** ou de **Executar fluxo**, abra **Paralelismo**. A escolha vale para a rodada.

| Modo | Quando usar |
|---|---|
| **Pasta compartilhada** | Padrão atual. Etapas independentes podem rodar ao mesmo tempo e editar os mesmos arquivos. |
| **Em sequência** | A equipe executa uma etapa por vez na pasta principal, inclusive sem Git. Útil para evitar duas gravações simultâneas. |
| **Worktrees** | Separe alterações independentes em branches e pastas Git próprias. A pasta de origem precisa ter um commit. |

1. Em **Worktrees**, marque as etapas que vão editar arquivos. Confira os destinos das dependências e o commit de base. As etapas sem marcação e sem dependência isolada continuam na pasta principal.
2. Clique em **Preparar pastas**. A criação local usa o commit de HEAD, sem copiar mudanças pendentes, arquivos novos ou ignorados da pasta de origem. O preparo não inicia agentes. As branches `clodagy/` e as pastas aparecem na prévia e ficam no disco mesmo se você desistir.
3. Confira a pasta de cada etapa e de cada receita. Clique em **Iniciar rodada** ou **Iniciar equipe**. Uma etapa que depende de uma única worktree herda essa pasta. Reserve essas dependentes para revisão, testes ou entrega sem editar o candidato. Para outra frente de edição, use uma etapa independente.
4. Em **Fluxo**, confira os avisos de arquivos em comum. Clique no papel para ver a branch e a pasta. Use **Comparar novamente** após uma edição externa. Caminhos em comum indicam possível sobreposição, sem afirmar que haverá conflito de merge.

![Dois agentes editando cadastro.txt em branches separadas e a integração pendente](docs/chat/paralelismo/fluxo.png)

### Integrar dependências

Quando uma etapa reúne duas ou mais worktrees, escolha **Integrar dependências** em **Paralelismo → Worktrees**. Sem essa opção, a etapa fica bloqueada para integração manual. Por exemplo, marque Cadastro A e Cadastro B como escritoras e faça QA depender das duas. Entrega pode depender apenas de QA.

1. As escritoras partem da mesma base. O Clodagy aguarda a conclusão das dependências e registra as versões entregues. A combinação usa commits locais e inclui as edições rastreadas, por meio de um índice temporário. Use `git add` para incluir arquivos novos antes de concluir a implementação. Arquivos ignorados ficam fora da combinação.
2. O Clodagy cria uma worktree conjunta com branch em `clodagy/integracao/`. QA, testes, receitas e entrega com o mesmo conjunto de origens usam essa pasta. Inclua na equipe as verificações que deseja executar. A combinação não acrescenta chamadas a modelos. Para Claude Code, confira e autorize o novo diretório na etapa.
3. Conflitos, versões alteradas, arquivos não rastreados visíveis ou versões incompatíveis no índice e no disco impedem a combinação. Confira o motivo no fluxo. Resolva o problema na origem e prepare uma nova rodada. As pastas e branches permanecem disponíveis.
4. Após a conclusão de toda a rodada, clique em **Revisar integração**. Confira o destino, os commits e o diff, marque a confirmação e clique em **Integrar localmente**. A candidata deve manter a versão validada e a branch de destino deve estar limpa e no commit base. Faça a revisão antes de substituir a rodada atual. O Clodagy não faz push.

![Duas implementações convergem em QA e Entrega na mesma worktree](docs/chat/protecao/fluxo.png)

Correção e retomada conferem a identidade da pasta e exigem que as etapas selecionadas usem um único destino. Para repetir etapas em várias origens, prepare outra rodada. Os [checkpoints](#checkpoints-e-integração-local) preservam a versão anterior à edição em cada pasta.

O isolamento separa arquivos de trabalho. As permissões continuam sendo as das CLIs locais. Bancos, portas, caches e outros recursos externos podem continuar compartilhados. As verificações usam capturas da versão em pontos específicos. Uma mudança desfeita entre capturas pode passar despercebida. O preparo desativa filtros externos do Git, portanto confira recursos como Git LFS antes de iniciar.

### Consumo e limites de equipes

Abra **Equipes → Consumo e limites** na revisão de uma rodada ou na tela de execução. No **Chat de equipe**, o botão também fica em **Fluxo**. Edite os valores e clique em **Salvar limites**. As preferências ficam neste computador e valem para todas as equipes desta janela, inclusive as de outros projetos.

![Consumo acumulado, limites das equipes e leitura de cota por perfil](docs/chat/eficiencia/limites.png)

| Controle | Padrão | Como funciona |
|---|---|---|
| Agentes simultâneos | Livre | Limita quantas etapas de equipe podem executar ao mesmo tempo. Com todas as vagas ocupadas, as próximas aguardam. Reduzir o limite preserva os turnos em andamento. |
| Rodadas por execução | Livre | A rodada inicial conta como uma. Cada retomada ou correção acrescenta uma rodada. |
| Correções por execução | 2 | Aceita de 1 a 8. Uma retomada após interrupção não gasta uma correção. |
| Tokens por execução | Livre | Soma o consumo informado pelas CLIs das etapas, incluindo rodadas anteriores da mesma execução. Ao atingir o teto, pausa novos envios. |
| Pausa preventiva | 90% de uso | Pausa novos envios ao perfil quando a CLI informa uso geral no percentual configurado ou emite um alerta de cota. |

O valor zero deixa livres os limites de agentes, rodadas e tokens. Nas correções, zero restaura o padrão de duas. Na pausa preventiva, zero desativa a pausa por cota baixa e mantém o bloqueio por cota esgotada.

**O teto atua entre envios.** Se dois agentes já estiverem trabalhando, ambos podem concluir e ultrapassá-lo. O painel indica **Sem medição** ou **medição parcial** quando faltam dados. A soma inclui entrada, cache e saída informados pelas etapas. Planejamento, síntese e conversas individuais ficam fora dela. O limite de agentes não controla processos internos da CLI, terminais nem receitas. Uma nova execução tem contadores próprios. Em históricos antigos, o aplicativo só pode recuperar o que ficou registrado.

**Para retomar após uma pausa**

1. Confira o motivo em **Fluxo**. Se o limite for de tokens ou rodadas, ajuste-o em **Consumo e limites** antes de continuar.
2. Se a cota baixou, aguarde a renovação. Em perfis compatíveis, use **Consultar cota**. A consulta usa a CLI instalada, sem enviar uma mensagem ao modelo. A leitura vale por até 15 minutos ou até a renovação indicada, o que ocorrer antes. O aplicativo guarda a causa da pausa e descarta os percentuais ao fechar.
3. Clique em **Retomar rodada**. Se não houver leitura atual, confira a disponibilidade no perfil local e marque a confirmação quando solicitada. Revise a pasta, as etapas pendentes e qualquer alteração deixada pela etapa interrompida.
4. Clique em **Confirmar retomada** para autorizar o envio. A renovação da cota e a reabertura do aplicativo, sozinhas, não reiniciam o trabalho. As [regras de retomada](#histórico-e-retomada) continuam valendo.

### Histórico e retomada

Em **Equipes → Histórico**, cada conversa de equipe e o fluxo tradicional do projeto mantêm a rodada atual e até 24 anteriores. Abra **Etapas e evidências** para ver o objetivo, critérios, decisões, erros, uso informado pelas CLIs, versão Git e resultados das validações disponíveis. Os links abrem as tarefas da rodada sem enviar pedidos. As rodadas arquivadas mantêm os recibos e vínculos. Os planos de execução completos ficam apenas na rodada atual.

Para retomar a última rodada com uma falha ou interrupção, inclusive depois de fechar o aplicativo, use **Fluxo** ou **Atividade**.

1. Escolha **Retomar rodada**. Confira a pasta, a versão do código, o que já foi feito e as etapas que executarão novamente. Uma etapa interrompida pode ter modificado arquivos antes de parar.
2. Use **Instruções e conhecimento** para consultar a memória de uma etapa e selecionar algum trecho necessário. Anexos, liberações, motivos de correção e respostas da rodada anterior ficam de fora do novo envio.
3. Clique em **Confirmar retomada** ou em **Voltar sem enviar**. O Clodagy confere a pasta original e a versão Git entre a prévia, a confirmação e o primeiro envio. Se a pasta mudou, prepare uma nova execução. Sem Git, confira os arquivos manualmente.
4. As etapas restantes começam em conversas novas. Os pareceres necessários são refeitos e as liberações manuais voltam a ser solicitadas. O histórico da execução anterior e os limites de correção continuam disponíveis. Para uma reprovação, use **Pedir correção**. Uma etapa cancelada não é reiniciada.

A retomada vale para rodadas iniciadas a partir da versão 0.40.0. Abrir uma conversa individual anterior permite continuar nela conforme o suporte da CLI. Vincular uma conversa sem projeto move os vínculos daquele grupo para a pasta escolhida. Uma mudança de pasta não autoriza a reexecução do plano antigo.

### Pareceres e evidências

**Exigir liberação** pede sua autorização antes de iniciar uma etapa. **Exigir parecer** avalia o resultado depois que a CLI termina. As duas opções podem ser usadas juntas. Novas importações da **seu-bugnaldo** já exigem parecer em Testes, Revisão e Validação QA, quando esses papéis estão presentes. Equipes salvas antes desta versão conservam a configuração anterior.

1. Edite **Regras e critérios** para salvar instruções comuns no modelo. Evite informações específicas de um projeto em equipes reutilizáveis.
2. Em **Revisar execução** ou na prévia do **Chat de equipe**, abra **Regras, evidências e conhecimento**. As edições nessa tela valem só para a rodada. Escolha a etapa, marque **Exigir parecer** e, se quiser, selecione uma receita de validação do projeto. Confira o comando e a pasta antes de iniciar.
3. Em **Fluxo**, selecione a etapa para ver a execução da CLI, a versão do código, o parecer, a evidência e, quando houver, o resultado da receita. **Abrir validação** abre a tarefa do terminal. A duração inclui a espera na fila.

| Resultado | Efeito na rodada |
|---|---|
| CLI encerrou com erro ou foi interrompida | As etapas dependentes ficam bloqueadas. |
| Parecer desfavorável | A etapa fica reprovada. Outros ramos independentes podem continuar. |
| Parecer ausente, inválido ou ambíguo | Confira a conversa e registre uma evidência para **Aprovar** ou **Reprovar**. |
| Parecer favorável | O Clodagy confere a versão Git. Se houver receita, exige que ela passe na mesma versão. |
| Código mudou ou a validação falhou | A entrega dependente fica bloqueada. Prepare outra rodada para validar a nova versão. |

O Clodagy pede ao agente um único objeto JSON na última linha da resposta. Exemplo de parecer negativo com evidência concreta.

```json
{"approved":false,"evidence":"O cadastro aceitou duas vezes o mesmo identificador."}
```

O relato do agente é uma declaração. A receita opcional executa de fato o comando exibido, com as permissões locais. As regras em texto orientam a CLI. A identificação da versão usa o commit, o índice e alterações locais detectadas pelo Git, incluindo arquivos novos visíveis e excluindo arquivos ignorados não rastreados. As conferências ocorrem antes da etapa, na validação e antes de liberar dependentes. Outros processos ainda podem editar a pasta. Sem repositório Git, um parecer favorável exige confirmação manual e a receita vinculada à versão fica indisponível. Se houver erro ao identificar um repositório, a execução protegida fica bloqueada.

### Corrigir uma etapa reprovada

Quando a rodada terminar, abra **Fluxo** ou **Atividade** e selecione o parecer reprovado ou a etapa bloqueada por uma falha própria de validação. **Pedir correção** abre uma prévia local. A ação funciona no fluxo tradicional e no chat de equipe.

1. Confira a pasta e o responsável. O Clodagy sugere uma implementação anterior concluída da qual a etapa depende. Se houver outros responsáveis possíveis, escolha um no seletor.
2. Edite o motivo, de até 1.500 caracteres. O rascunho começa com a primeira linha da evidência de reprovação ou um resumo da falha local. Apenas o responsável pela correção recebe esse motivo. Confira se ele basta para reproduzir o problema.
3. Confira as etapas, as liberações e os comandos que voltarão a executar. Se necessário, selecione uma etapa e abra **Instruções e conhecimento** para incluir uma referência. A configuração original da rodada é preservada. As respostas, notas de liberação e referências da tentativa anterior não são reenviadas automaticamente.
4. Use **Iniciar correção** para autorizar a nova rodada ou **Voltar sem enviar** para descartar o rascunho. As etapas que exigem liberação ainda aguardam sua ação. Se uma receita tiver mudado, prepare uma nova rodada.
5. Confira os novos pareceres. **Correções anteriores** mostra os recibos e os vínculos com as tarefas do ciclo atual. Cada correção abre novas conversas, preserva a revisão independente e exige novas validações. A entrega continua subordinada às dependências do plano.

O ciclo para ao repetir a mesma falha no mesmo papel ou ao atingir o [limite de correções](#consumo-e-limites-de-equipes), que por padrão é de duas. Para uma nova abordagem, prepare outra rodada. Execuções anteriores à versão 0.39.0 não armazenavam as instruções aprovadas por rodada e precisam de uma nova execução para oferecer a correção. Uma rodada sem responsável elegível ou com dependências incompatíveis também precisa de um novo plano.

**Consumo de contexto.** A prévia mostra quantos pedidos e caracteres foram preparados. O planejamento da correção é local e dispensa uma chamada ao orquestrador. A economia depende das instruções e etapas que deixaram de ser enviadas. Depois de cada turno, o Clodagy registra o uso informado pela CLI do agente, incluindo cache e saída. A indicação de cobertura distingue medições parciais. O total dos agentes exclui planejamento, síntese e mensagens posteriores. Veja os [testes com triagem longa e curta](docs/VALIDACAO-0.39.0.md#volume-de-texto).

### Sugestões de memória

Na revisão de uma equipe, abra **Regras, evidências e conhecimento** e selecione a etapa. Em correções e retomadas, escolha a etapa em **Instruções e conhecimento**. Quando houver correspondências, **Sugestões de memória** mostra até quatro opções, com a origem e os termos em comum.

![Sugestão de um aprendizado para QA na revisão da rodada](docs/chat/inteligencia/sugestoes.png)

A busca local compara palavras do objetivo, da instrução e do papel, nessa ordem de importância. Ela ignora diferenças de acentuação e maiúsculas. Só o nome do papel em comum não basta. O Clodagy consulta os aprendizados permitidos para a etapa e os títulos e objetivos de tarefas anteriores do mesmo projeto, equipe e papel. Conversas sem projeto ficam fora desse acervo.

Ao clicar em **Consultar GALES**, você também habilita sugestões pelo nome dos documentos e pelo texto das notas já carregadas do catálogo local. A classificação dispensa consultas a modelos, leitura em massa de documentos e abertura de conversas completas.

1. Clique em uma sugestão para abrir a prévia. Para uma conversa, o Clodagy tenta o `ai-memory` e oferece o histórico local se ele estiver indisponível.
2. Revise o texto, prepare um rascunho e edite o trecho de até 2.000 caracteres.
3. Clique em **Adicionar trecho à etapa** e confira o destino antes de confirmar a rodada. Abrir uma sugestão ou deixar o rascunho pronto não anexa conteúdo. Somente a etapa escolhida recebe diretamente o trecho.

### Memória por papel

Na revisão da rodada, abra **Regras, evidências e conhecimento**, selecione a etapa e clique em **Consultar memória deste papel**. A lista reúne até 30 tarefas anteriores vinculadas ao mesmo projeto, nome de equipe e nome de papel. Os nomes devem coincidir exatamente. Selecione uma tarefa para ler o registro do `ai-memory`. Quando ele não estiver disponível, use **Ver histórico local desta tarefa**.

Selecione o texto na prévia, clique em **Usar seleção como rascunho**, edite e confirme com **Adicionar trecho à etapa**. O limite é de 2.000 caracteres. O trecho selecionado vai somente no pedido da etapa escolhida. A revisão independente não recebe automaticamente o relato de quem implementou. Consultar memória não inicia outro turno. As conversas sem projeto não consultam esse acervo.

Para guardar uma decisão ou orientação, marque **Restringir a** antes de **Salvar aprendizado**. A nota será oferecida na revisão apenas para a equipe e o papel de origem. Sem a marcação, a nota continua disponível para todos os papéis do projeto. O usuário pode gerenciar as notas no painel do projeto.

### Conhecimento da equipe

- **Aprendizados do projeto** fica abaixo dos detalhes de uma etapa com tarefa, em **Fluxo** ou **Atividade**. Salve uma nota curta sobre uma regra, um erro ou uma verificação. Até 200 notas de 2.000 caracteres por projeto ficam no workspace local. É possível remover notas. Conversas sem projeto não compartilham esse acervo.
- **Consultar GALES** lê o catálogo local sob demanda. Procura `conhecimento-gales` em `QA_SOURCES_ROOT`, no `sources_root` de `gales-qa.json` do perfil Claude e em `/opt/sources`. Lista arquivos Markdown de `rotinas`, `codigo` e `armadilhas`. Também lê as colunas de aprendizado e as armadilhas em `gales/TAREFAS.md` e `gales/ARMADILHAS.md` a partir de `dados_dir` da seu-bugnaldo ou de `~/.local/share/seu-bugnaldo`. A consulta preserva os arquivos originais.
- Na revisão, escolha o papel, filtre as fontes e passe a seleção para o rascunho. Revise o texto e clique em **Adicionar trecho à etapa**. Só o trecho anexado, de até 2.000 caracteres, entra diretamente no pedido desse papel. A prévia de um documento mostra até 12.000 caracteres. O envio usa a CLI configurada e fica no histórico da conversa. O agente pode reproduzir o trecho em respostas que você decidir compartilhar com outros papéis ou com o orquestrador.

O histórico e o `ai-memory` da conversa continuam separados dessas notas. Salvar uma nota ou consultar o catálogo não inicia agentes, não importa conversas em massa e não publica nada no GitLab.

Abra **Gerenciar equipes** na lateral da sala ou **Gerenciar → Gerenciar equipes salvas** na Biblioteca. Escolha **Excluir…** ao lado do modelo salvo e confirme pelo nome. Conversas, execuções e agendamentos guardam suas próprias cópias. Use **Nova equipe** no mesmo painel para abrir um rascunho.

### Montar uma equipe a partir de uma skill

1. Em **Equipes → Biblioteca**, escolha **Importar skill…**. Em janelas pequenas, abra **Criar → Importar skill…**. Se estiver vendo a última execução concluída, use **Nova execução** antes. Busque por nome ou informe o caminho da pasta ou do arquivo `SKILL.md`. A busca local cobre `.agents/skills`, `.codex/skills` e `.claude/skills` na pasta da conversa e na pasta pessoal.
2. Escolha o perfil local e o fluxo. Selecione cada etapa na prévia para conferir a instrução, o modelo, o esforço e as dependências. **Usar no editor** cria uma cópia editável. **Esc** sai da prévia. **Desfazer importação** recupera o rascunho anterior enquanto a cópia ainda não foi salva.
3. Revise as etapas e use **Salvar** para guardar o modelo no computador. **Reimportar…** lê a versão atual da skill e propõe outra equipe. Os diagramas fixos guardam uma cópia do texto. O modo **Fluxo completo** usa a instalação local na hora da execução.
4. Preencha o objetivo comum, revise a execução e só então escolha **Iniciar equipe**. Em uma etapa pendente de liberação, você pode acrescentar um SHA, roteiro ou outra referência exclusiva daquela conversa. O texto enviado fica no histórico. Não inclua credenciais.

![Prévia do fluxo de implementação com quatro sessões](docs/chat/equipes-skills/implementacao.png)

**seu-bugnaldo → Fluxo completo** entrega o pedido a uma sessão de orquestração da CLI escolhida. A sessão abre o `SKILL.md` instalado, resolve as referências e os scripts a partir da pasta da skill e segue o modo do pedido. Para levantar erros de uma fila e apresentar o diagnóstico, use um objetivo de leitura e indique o projeto e a fila. Para implementar, indique o item e os critérios. Abra a conversa da etapa para acompanhar ferramentas, aprovações e subagentes. Para responder ao mesmo orquestrador, use essa conversa ou confirme a continuação no [chat de equipe](#chat-de-equipe). A disponibilidade de agentes nomeados, ferramentas e hooks depende do perfil local da CLI. O Clodagy verifica o SKILL.md antes do envio. A CLI consulta esse arquivo para decidir os papéis, os encaminhamentos e os scripts do pedido. A prévia mostra os modos da tabela do `SKILL.md`. Se a seção de referência começa com uma sequência numerada, os cartões seguem essa ordem. Para referências em texto corrido, a prévia mostra a orientação inicial e a condição de encerramento. A seleção de um cartão serve para consultar a documentação. Durante a execução, **Progresso do SKILL.md** mostra as fases relatadas pelo orquestrador e destaca os cartões associados a atividades observadas nos subagentes da seu-bugnaldo. Roteiro de QA e validação independente têm registros separados. A rodada permanece ativa enquanto a CLI indica subagentes em execução ou aguardando decisão. Ao trocar de perfil após um limite, a revisão de contexto oferece a opção de enviar a skill e a última etapa informada para a nova sessão. Em **Chat de equipe**, a mensagem abre uma revisão da rodada antes da execução. A retomada da sessão requer revisão no computador. Para um plano novo compatível, com a permissão de decisões ativa, você também pode [revisar o plano da skill pelo celular](#decisões-de-equipe-pelo-celular).

**Implementar**, **Só QA** e **Só testes** são diagramas fixos. Em **Implementar**, selecione Júnior, Pleno ou Sênior. O desenvolvimento e o roteiro de QA podem começar juntos. Testes aguardam o desenvolvedor e a validação funciona em uma nova conversa. **Triagem** acrescenta uma etapa inicial e **Alto risco** seleciona Sênior e acrescenta revisão independente. As etapas com dependências pedem liberação. Ao liberar, informe o SHA e os caminhos dos artefatos necessários. Se habilitar o compartilhamento na prévia, as etapas recebem trechos das respostas de dependências diretas, com exceção da revisão independente. No Codex, **Dev com Sol médio** ajusta o desenvolvedor para GPT-6.2 Sol com esforço médio. Para outro papel, use **Usar Sol médio** ou **Usar perfil da skill** na prévia da etapa. Para mudar uma equipe antiga para o modo que usa a instalação, abra **Reimportar… → Fluxo completo → Usar no editor → Salvar**.

**Outras skills** podem virar uma etapa com o texto do `SKILL.md` ou uma sequência editável em **Por papel**. O leitor reconhece `assets/codex-agents/*.toml`, `assets/claude-agents/*.md` e `assets/antigravity-agents/*/agent.md`. Confira a ordem e remova papéis alternativos antes de executar em sequência. O limite é de oito etapas, 32.000 caracteres por instrução e 64.000 bytes por pedido completo. A leitura local dispensa IA e não executa scripts.

**Sugerir com IA…** é opcional e requer Claude Code local compatível. Revise o pedido antes de confirmar o envio. O nome e o conteúdo de `SKILL.md` podem ser enviados ao provedor da CLI e consumir cota. O Clodagy não anexa os arquivos dos papéis nem o projeto. A proposta exige liberação de cada etapa por padrão. O perfil escolhido para executar a equipe pode ser outro.

**Permissões e orquestração.** Importe apenas fontes confiáveis. A cópia contém instruções e pode incluir modelo e esforço. Verifique sua disponibilidade na CLI. Hooks, restrições de ferramentas e modos de isolamento definidos na skill não são instalados pelo importador. As permissões efetivas são as de cada CLI. A equipe usa a pasta da conversa principal. Cabe a você conferir as evidências, liberar as etapas e decidir sobre a entrega. O estado **Concluída** indica o fim do turno e não comprova aprovação do resultado.

## Delegar entre CLIs

Na conversa principal, abra **Subagentes → + Delegar**. Confira a pasta efetiva, a branch quando disponível e as outras tarefas com abas abertas na mesma pasta. A pasta compartilhada é a opção inicial. Em um projeto Git vinculado, marque **Usar branch e pasta próprias (worktree)** para abrir a subtarefa em outro checkout. Confira o commit exibido e o aviso de alterações locais. A worktree começa naquele commit e preserva a subpasta de trabalho. Edições ainda sem commit permanecem na pasta original. A integração das branches fica a seu critério.

- **Delegar instrução** permite escrever a subtarefa, escolher um perfil local com suporte ao chat e clicar em **Delegar e iniciar**.
- **Pedir proposta ao principal** pede uma instrução ao agente da conversa. Quando ele terminar, clique em **Revisar proposta**, edite o texto, escolha a CLI e confirme em **Delegar e iniciar**. A proposta usa um turno do principal. A confirmação inicia o turno do executor.

Em **CLI executora**, é possível usar o mesmo perfil em uma conversa separada. **Consultar CLI** solicita o catálogo do perfil sem enviar instruções ao modelo. Escolha o modelo e, quando disponível, o esforço de raciocínio. A escolha vale desde o primeiro envio da subtarefa. Trocar de perfil limpa as duas opções. Para o Claude, a consulta pode pedir a confirmação da pasta. Perfis do Claude com argumentos que retomam ou fixam uma sessão ficam fora da delegação.

Na conversa principal, expanda **Detalhes da execução** no resultado de um subagente. O cartão reúne a origem, a instrução disponível, a duração observada e as operações recentes que a CLI informou. O Clodagy guarda localmente até 64 resultados por tarefa, com até 24 operações por resultado. Cada operação contém a categoria e o estado. Os detalhes dependem dos eventos disponíveis em cada CLI.

Por exemplo, uma conversa com `claude-empresa` pode delegar ao Codex e ao Antigravity (`agy`). Cada executor recebe a instrução revisada, abre sua própria conversa na pasta escolhida e usa a autenticação e as permissões do perfil. Cada conversa mantém seu histórico e sua memória. Cada CLI responde pelo próprio consumo.

O painel mostra o perfil, o estado, a atividade recente e a saída recebida de cada executor. Em subtarefas com conversa própria, use **Abrir conversa** para responder aos pedidos de permissão ou interromper aquele agente. **Levar resultado ao principal** acrescenta a última resposta concluída ao rascunho da conversa de origem. Você pode editá-la antes de enviar.

Durante um turno do Codex CLI ou do Claude Code, use **Enviar** ou **Ctrl+Enter** para acrescentar uma mensagem à conversa. O Codex a recebe no turno em andamento. O Claude a lê assim que as ferramentas em execução liberam a vez. Em **Priorizar agora**, o Claude pode mover o trabalho compatível para segundo plano e atender antes. Se a CLI não conseguir mover o trabalho, o turno atual pode ser interrompido. O botão quadrado continua disponível para encerrar a execução explicitamente.

As conversas e os terminais do Claude Code compartilham uma fila de validações, inclusive entre projetos e perfis. Instalações como `npm ci`, testes, verificações de tipos e builds reconhecidos pelo Clodagy aguardam a validação em andamento. A fila intercepta os executáveis encontrados no `PATH` da sessão. Chamadas por caminho direto e o paralelismo interno de uma ferramenta ficam a cargo do próprio comando.

O vínculo entre abas é salvo ao sair. Fechar a conversa principal mantém as subtarefas em suas próprias abas. As delegações nativas que Claude ou Codex informam pelo protocolo continuam visíveis com o ícone da CLI de origem. A delegação entre CLIs é coordenada pelo Clodagy.

![Escolha do executor com os perfis locais de Claude, Codex e Antigravity](docs/chat/subagentes/delegar-cli-0.15.png)

O ensaio gráfico abaixo usa Pillow e três processos locais de teste. Verifica proposta, aprovação, instrução manual, isolamento de contexto, retorno ao rascunho e restauração.

```sh
xvfb-run -a -s '-screen 0 1500x950x24' python3 scripts/validate_chat.py --delegation
xvfb-run -a -s '-screen 0 1500x1000x24' python3 scripts/validate_chat.py --delegation-models
xvfb-run -a -s '-screen 0 1500x1000x24' python3 scripts/validate_recovery.py
xvfb-run -a -s '-screen 0 1500x1000x24' python3 scripts/validate_teams.py
xvfb-run -a -s '-screen 0 1500x1000x24' python3 scripts/validate_teams.py --light --case failure
xvfb-run -a -s '-screen 0 1500x1000x24' python3 scripts/validate_teams.py --case cancel
xvfb-run -a -s '-screen 0 1500x1000x24' python3 scripts/validate_teams.py --case restart
```

## Escolher o modelo da conversa

No rodapé da mensagem, escolha o **perfil** e clique em **Modelo** ou no nome do modelo atual. O menu abre junto ao controle e marca a escolha atual. Digite um nome ou identificador, use **↑** e **↓** para percorrer a busca e **Enter** para selecionar. **Esc** fecha a lista e devolve o foco ao rascunho. O primeiro envio inicia a sessão. Nas mensagens seguintes, é possível mudar o modelo entre turnos e continuar na mesma sessão da CLI. **Padrão do perfil** devolve a escolha à ferramenta.

Cada aba salva sua escolha ao fechar o aplicativo. Ao trocar de perfil pelo campo de mensagem, o histórico e o rascunho continuam na aba e o novo perfil começa no padrão. Em uma tarefa com histórico, o Clodagy prepara um resumo a partir do ai-memory e do histórico local. Se a leitura falhar, a janela avisa e mantém o resumo local. Confira o destino e clique em **Compartilhar e continuar**. Nenhuma mensagem é enviada ao abrir a janela. Para conferir o texto inteiro, editar o resumo ou incluir trechos adicionais, use **Personalizar** e depois **Revisar envio**.

O catálogo é consultado na CLI instalada, com o perfil e a pasta da conversa. No Codex, o aplicativo lê `model/list` e passa o identificador em `turn/start`. No Claude Code, inclusive `claude-empresa`, lê os modelos da inicialização e aguarda a confirmação de `set_model`. No Antigravity (`agy`), abre uma sessão ACP de consulta, lê `availableModels` e usa `session/set_model` na sessão da conversa. Uma falha de consulta aparece no seletor, com a opção **Consultar novamente**. Em abas de terminal, a escolha do modelo é feita na interface da própria CLI.

A validação em Linux/X11 consultou os catálogos das três CLIs instaladas. O teste gráfico abaixo usa uma CLI de teste local para verificar qual modelo foi enviado, a persistência da escolha, a troca de perfil e o retorno ao padrão na mesma sessão.

```sh
xvfb-run -a -s '-screen 0 1500x950x24' python3 scripts/validate_chat.py --models
```

## Escolher o esforço de raciocínio

Clique no raio ao lado do modelo no rodapé da conversa. O cartão mostra o esforço e, logo abaixo, o modelo. Clique em uma marca ou arraste o cursor para ajustar o próximo envio. Com o foco na barra, **←** e **→** percorrem os níveis, **Home** volta a **Automático** e **End** escolhe o último nível disponível. A primeira marca e a seta circular restauram o esforço automático. **Esc** fecha o cartão.

Clique no nome do modelo dentro do cartão para abrir a busca. Ao escolher outro modelo, o cartão volta à barra com os níveis anunciados pela CLI para ele. A tarefa salva a escolha entre envios. A troca de modelo ou perfil restaura **Automático**. Os controles ficam disponíveis entre turnos.

No Codex, o esforço segue no campo `effort` do turno. No Claude, inclusive em perfis como `claude-empresa`, o aplicativo aguarda a confirmação de `apply_flag_settings` antes de enviar a mensagem. O perfil e os limites da organização continuam determinando o esforço efetivo. No Antigravity, a seleção usa a variante de modelo anunciada pela própria sessão ACP. **Automático** restaura a configuração inicial ou a variante selecionada. Se a CLI não informar níveis para o modelo, o seletor explica a disponibilidade.

![Campo de mensagem com skill, perfil, modelo e esforço](docs/chat/compositor-0.14.png)

A captura mostra o modelo **GPT-6.2-Astra** escolhido no catálogo do Codex instalado. Na build Linux/X11, selecionamos **Extra alto** por clique e mudamos para **Alto** pelo teclado após reduzir a janela de 1130 × 740 para 500 × 430. A consulta e os ajustes aconteceram antes da primeira mensagem. O ensaio `--models` também verifica arraste, retorno ao automático, navegação entre o modelo e a barra e o valor efetivamente enviado a uma CLI de teste.

![Cartão de esforço com o modelo GPT-6.2-Astra do Codex local](docs/chat/esforco-0.16.png)

## Consultar os limites do perfil

Em **Agentes locais**, clique em **Consultar limites** no cartão do perfil. A leitura abre no próprio cartão. Você pode manter vários cartões abertos para comparar os perfis, atualizar cada leitura ou recolhê-la. Essa consulta funciona mesmo sem um projeto aberto.

No chat, abra **+ → Limites de uso**. A consulta usa o perfil selecionado naquela conversa e pode ser feita antes do primeiro envio ou durante uma tarefa. Cada linha mostra a janela informada pela CLI, o percentual já usado e, quando disponível, a renovação em hora local. Use **Consultar novamente** para obter outra leitura. Os percentuais ficam apenas na memória da janela.

Consultas verificadas no Linux com Codex CLI 0.172.0 (`account/rateLimits/read`) e Claude Code 2.1.333 no perfil `claude-empresa` (`get_usage`). Ambas consultam a CLI local sem enviar uma mensagem ao modelo. Os dados dependem da versão, do login e do tipo de conta. Para Antigravity (`agy`), o protocolo integrado ainda não fornece essa consulta. Uma resposta vazia ou uma falha tem indicação própria.

### Acompanhar tokens e custo por tarefa

Clique em **Uso da tarefa**, no rodapé do chat, para abrir o painel à direita. Ele mostra tokens acumulados, entrada, cache e saída, além das abas **Por turno** e **Por agente**. A medição começa com os eventos recebidos nesta versão. O total fica salvo com a conversa e o detalhamento reúne até 100 turnos recentes. Subtarefas vinculadas entram no total quando têm medição disponível.

O contador aproveita os eventos das CLIs durante o trabalho. A consulta de cobrança do Codex usa os metadados da própria conversa. Nenhuma dessas operações envia mensagens ao modelo ou consome tokens de inferência. Os valores em dinheiro são estimativas da CLI ou referências da tarifa padrão de modelos identificados. Contas de assinatura aparecem como **Assinatura** quando falta atribuição de custo em dinheiro. Créditos estimados aparecem quando o provedor os informa. Buscas web aparecem no turno quando a CLI as registra. [Protocolo do Codex](https://learn.chatgpt.com/docs/app-server) · [Custos do Claude Code](https://code.claude.com/docs/en/agent-sdk/cost-tracking)

## Memória e skills no chat

Uma tarefa pode começar com `claude-empresa` e continuar com Codex na mesma aba. Com o **ai-memory** instalado, as conversas novas têm uma memória local por tarefa, mesmo quando duas abas compartilham a pasta. Use **+ → Escolher skill** para consultar as skills do perfil. A atividade aparece na conversa e o PID pode ser consultado em **···**. [Configuração, teste com duas tarefas e medições da versão 0.6.0](docs/memoria/README.md).

No campo da conversa, digite **/** para abrir o seletor. Busque pelo nome ou pela descrição, use **↑/↓** para navegar e pressione **Enter** para anexar a skill ao rascunho. Passe o mouse sobre um resultado para ler a descrição completa. [Seletor em Linux, com uma CLI de teste](docs/chat/seletor-skills-0.22.png).

## Acompanhar pelo celular

O **Clodagy Mobile 2.0** está disponível desde o Clodagy 0.48.0 para Linux. O celular usa o navegador ou um atalho instalado na tela inicial. As CLIs, os arquivos, a memória de trabalho e os processos continuam no computador. O painel não exige uma chave de API adicional.

Nas mensagens de agentes, o painel formata títulos, listas, citações, código e tabelas. Deslize uma tabela larga para os lados para ler as outras colunas. **Copiar** envia para a área de transferência o texto original que chegou ao painel, inclusive a marcação. O histórico disponível no computador pode ser mais extenso. [Exemplo de relatório no celular](docs/chat/consolidacao-0.60/subagente-390-claro.png)

Com o Clodagy aberto, entre em **Preferências → Acesso remoto → Ativar acesso remoto**. Para acessar de fora, conecte o computador e o celular à mesma rede Tailscale e habilite o HTTPS do Tailscale Serve. Depois, use **Copiar link privado** e abra o link no navegador do celular. O botão **Abrir painel neste PC** permite conferir o painel na máquina que está rodando o Clodagy. [Instalação do Tailscale](https://tailscale.com/docs/install) · [Tailscale Serve](https://tailscale.com/docs/features/tailscale-serve)

No Linux, se o Serve recusar a operação por falta de permissão, configure o usuário que roda o Clodagy como operador no Tailscale. [Permissão de operador no Linux](https://tailscale.com/docs/reference/troubleshooting/linux/linux-operator-permission)

A navegação fica na parte inferior em telas estreitas e no topo em telas maiores.

| Área | Como usar |
|---|---|
| [Tarefas](docs/chat/mobile/tarefas.png) | Busque por tarefa, projeto ou perfil. Abra a conversa para enviar mensagens, ver a resposta em andamento e acompanhar subagentes. |
| [Equipes](docs/chat/mobile/equipe.png) | Em **Nova sala**, escolha uma equipe salva, o coordenador e, se quiser, um projeto. Criar a sala não inicia uma rodada. Envie uma mensagem para falar com o coordenador. |
| [Quadro da sala](docs/chat/quadro/celular.png) | Abra uma sala com cartões em **Equipes → Quadro** para consultar títulos, responsáveis e estados. Edite e selecione o cartão no computador. O celular pode confirmar o plano de um cartão já preparado. |
| [Pendências](docs/chat/mobile/pendencias.png) | Abra aprovações da CLI, falhas e respostas para revisar. Veja onde tomar cada decisão de equipe e toque para abrir a revisão. |
| [Painel](docs/chat/mobile/painel.png) | Consulte CPU, RAM e swap do computador inteiro, agentes e subagentes ativos do Clodagy. Toque nos totais para filtrar tarefas em execução ou abrir pendências. |

Na sala, toque no nome de um agente para abrir a conversa dele. Em **Fluxo**, toque em uma etapa para conferir perfil, estado, dependências e atividade. Use a pinça ou os botões **−** e **+** para ampliar ou reduzir, arraste para navegar e toque em **Ajustar** para reenquadrar. A lista abaixo do [diagrama](docs/chat/mobile/fluxo.png) oferece as mesmas etapas. As aprovações de CLI compatíveis continuam disponíveis na conversa pelo celular.

### Decisões de equipe pelo celular

Com o acesso remoto ativo, marque **Preferências → Acesso remoto → Permitir decisões de equipe pelo celular** no computador. A opção começa desligada. **Quem tiver o link privado do painel poderá tomar decisões e autorizar a execução de skills locais enquanto a permissão estiver ativa.** Convites para acompanhar ou comentar uma sala continuam sem acesso aos controles. Desmarque a opção para voltar ao acompanhamento. Desativar o acesso ou fechar o Clodagy também encerra a permissão, mesmo com **Manter link ao reabrir**.

Abra **Pendências** no celular. A lista indica se cada decisão pode ser tomada pelo celular ou exige o computador. Toque em uma pendência para ir a **Equipes → Fluxo**. Confira a sala, o projeto, o objetivo e o efeito da ação antes de confirmar.

| Em Fluxo | O que você pode fazer |
|---|---|
| [Revisar plano](docs/chat/supervisao/plano.png) | Ver instruções, executores, restrições, critérios e dependências. **Iniciar plano** autoriza o envio das etapas prontas e pode consumir a cota dos perfis. **Descartar plano** encerra a revisão sem iniciar a rodada. |
| [Revisar liberação](docs/chat/supervisao/liberacao.png) | **Liberar etapa** devolve a etapa à fila. **Recusar etapa** cancela essa etapa e bloqueia as que dependem dela. Os outros ramos podem continuar. |
| [Revisar parecer](docs/chat/supervisao/parecer.png) | Confira o trecho da resposta original e, se necessário, abra a conversa completa. Escreva de 1 a 4.000 caracteres de evidência para aprovar ou reprovar. As verificações locais continuam valendo antes de liberar as próximas etapas. |
| [Lote de cartões](docs/chat/supervisao/lote.png) | Acompanhe o cartão atual, a fila, o consumo e o limite de tokens mesmo com a permissão desligada. Com a permissão ativa, use **Cancelar lote** durante a espera ou **Parar após este cartão** durante a execução. A seleção e o início do lote ficam no computador. |

Em **Equipes → Chat de equipe**, um pedido como `@todos confira os critérios do cadastro` abre a revisão de uma rodada. No celular, toque na pendência da sala e abra **Equipes → Fluxo → Revisar plano**. Uma rodada já iniciada só oferece controles nos pontos que aguardam uma decisão.

Na [revisão de seu-bugnaldo · Fluxo completo](docs/chat/aprovacoes/skill.png), confira o nome da skill e os modos e etapas documentados. O orquestrador escolhe o modo conforme o pedido. A skill usa as permissões da CLI no computador. O painel mostra os títulos das etapas e mantém no computador o documento, os caminhos da instalação e os scripts.

Confira também [modelo e esforço](docs/chat/aprovacoes/modelo.png) quando definidos, a execução em sequência, os checkpoints e o cartão da rodada. Compartilhar respostas permite enviar trechos às etapas dependentes. A síntese final usa um turno adicional do orquestrador.

Revise no computador os planos com SSH, pastas isoladas, continuidade de papéis, contexto compartilhado do quadro, referências locais anexadas, apoios, receitas de validação ou importação manual vinculada a um documento. O mesmo vale quando é preciso autorizar uma pasta, há uma edição local pendente ou a prévia excede o limite.

Se a proposta, o `SKILL.md` ou um guia usado para montar a prévia mudar, a confirmação anterior perde a validade. Isso também ocorre se a decisão já foi atendida ou a permissão foi revogada. Atualize o painel e volte a **Pendências**. [Veja os testes e as capturas da versão 0.57.0](docs/VALIDACAO-0.57.0.md).

### Instalação do painel, notificações e conexão

No celular, abra **Painel → Neste dispositivo → Instalar Clodagy** e siga as instruções do navegador. No Firefox para Android, procure **Instalar** ou **Adicionar à tela inicial** no menu ⋮. No Safari do iPhone, use **Compartilhar → Adicionar à Tela de Início**. O ícone abre o painel sem a chave no endereço. Ao entrar pelo ícone, a opção de instalação fica oculta.

No Chrome para Android, depois de tocar em **Instalar**, aguarde a confirmação do sistema. Se aparecer **Adicionar à tela inicial**, confirme também essa etapa. Se o menu do Chrome ainda não oferecer a instalação, tente reabrir o navegador e acessar o painel novamente. Procure o ícone **Clodagy** nas páginas da tela inicial. Ele pode abrir o painel em janela própria mesmo sem aparecer na lista de aplicativos instalados.

No primeiro acesso pelo ícone, cole o link privado completo e toque em **Conectar**. Se a rede privada recusar a conexão, confira o Tailscale e toque em **Tentar novamente**. O painel consulta o estado atual sem repetir envios ou decisões. Se o computador recusar o link, copie um novo em **Preferências → Acesso remoto**.

Para entrar de novo sem copiar o link, marque **Lembrar este link** ao conectar ou ative a opção no **Painel**. Na próxima vez que a tela de conexão aparecer, toque em **Reconectar** em **Links recentes**. Alguns celulares usam armazenamentos separados para o navegador e o app instalado.

**Use essa opção apenas em um aparelho pessoal.** Quem usar o mesmo perfil poderá reabrir o painel. O histórico guarda até três links aceitos para o mesmo endereço e porta, do mais recente ao mais antigo. Toque em **Esquecer** ou desligue **Lembrar este link** no Painel para remover o acesso salvo neste aparelho. A sessão aberta continua funcionando. Se o computador recusar um link, o painel o remove da lista.

Por padrão, a chave fica apenas na sessão da aba quando o navegador permite. O Clodagy não salva conversas em cache para acesso offline.

Para conferir os avisos, abra o painel por HTTPS, ative **Notificações** em **Neste dispositivo** e autorize o navegador e o sistema quando solicitado. Toque em **Enviar notificação de teste** e procure o aviso do Clodagy na central de notificações. O teste é local e não cria tarefas nem chama agentes. Se a permissão estiver bloqueada, confira as configurações do site e as permissões do navegador no aparelho.

Ao tocar no aviso de teste, você volta ao **Painel**. O aviso de uma tarefa abre a conversa. Decisões de equipe e avisos agrupados levam a **Pendências**. Após recarregar, a aba pode recuperar o destino pelo armazenamento da sessão. Se o navegador bloquear esse armazenamento ou houver mais de uma aba com o mesmo aviso, volte à sessão original pelo seletor de abas.

Enquanto o painel está aberto, ele compara as atualizações e envia avisos de conclusão, falha ou aprovação, sem incluir mensagens ou nomes de projetos. O navegador pode atrasar ou pausar as consultas em segundo plano. **Fechar o painel interrompe os avisos.** Se o Firefox para Android abrir uma aba diferente ao tocar no aviso, volte ao Clodagy pelos aplicativos recentes para ver o destino na janela instalada.

Com o painel visível e conectado, o **Modo econômico** muda o intervalo entre consultas de 1 para 6 segundos. O botão de atualização consulta o computador na hora. Em segundo plano, o painel só consulta se as notificações estiverem habilitadas, a cada 15 segundos no modo normal ou 60 segundos no econômico. A medição do computador ocorre apenas com o Painel visível. Esse ajuste reduz consultas de rede e não altera o contexto das CLIs.

Use **Nova conversa** para escolher um agente e começar em um projeto cadastrado ou sem projeto. O nome é opcional. A conversa aparece também na lista de tarefas do computador.

No celular, toque em **Minimizar** para voltar às tarefas e guardar a conversa na barra inferior. Toque no nome para reabrir com o rascunho que estava escrevendo.

Se o Claude Code pedir confirmação na primeira mensagem, confira o caminho em **Confiar nesta pasta?** e toque em **Autorizar pasta** no celular. A autorização vale até fechar o Clodagy.

Para o link continuar válido depois de fechar e abrir o Clodagy no computador, ative **Preferências → Acesso remoto → Manter link ao reabrir** quando o link privado estiver disponível. O Clodagy retoma o acesso com o mesmo link enquanto o nome do computador no Tailscale for o mesmo. Use **Desativar** no computador para revogar o link em todos os aparelhos.

Mantenha o computador acordado, conectado e com o Clodagy aberto. O painel funciona com a janela minimizada ou a tela bloqueada. O link concede acesso às conversas.

## Abrir

No pacote extraído, execute `./clodagy`. Na pasta do código-fonte, execute a build de produção. O argumento de pasta é opcional.

```sh
./target/release/clodagy
./target/release/clodagy /caminho/do/projeto
```

Sem uma CLI disponível, abra **Agentes locais** para verificar a instalação e o caminho do executável. Com uma CLI pronta, também é possível escolher **Criar tarefa sem projeto** para usar uma pasta própria da tarefa.

1. Clique em **Abrir pasta de projeto** ou no **+** ao lado de **Projetos**, navegue pelas subpastas ou digite o caminho e confirme.
2. No projeto vazio, escolha um perfil e clique em **Configurar tarefa**. A lateral também oferece **Nova tarefa**. Confirme a pasta, o agente e o perfil de execução. Se quiser, dê um nome à tarefa. Use **Iniciar conversa** para os perfis com chat disponível ou **Abrir terminal** para a interface da própria CLI.
3. Para abrir outra tarefa, clique em **Nova tarefa** na lateral. Arraste uma aba para reordenar ou para a borda de um painel para dividir. Também é possível mover uma das abas de um painel pelo menu **···** no chat ou **Ações** no terminal, escolhendo **Dividir à direita** ou **Dividir abaixo**. Arraste o separador para redimensionar.
4. Mude de projeto pela barra lateral. O aviso acima dos terminais identifica sessões que compartilham uma pasta.
5. No chat, use o botão quadrado de interrupção para encerrar a execução da tarefa ou **···** para renomear e fechar a aba. No terminal, os controles ficam em **Ações**. O fechamento do aplicativo informa quantas sessões serão encerradas.

### Abrir um projeto

Clique no **+** ao lado de **Projetos** ou use **Ctrl+Alt+O**. Clique numa subpasta para navegar e use **Pasta superior** para voltar um nível. Marque **Ocultas** para mostrar as pastas que começam com ponto. Para informar o caminho diretamente, digite-o e use **Ver subpastas** para navegar ou **Enter** para confirmar. Se a pasta estiver indisponível, o diálogo mantém o caminho e devolve o foco ao campo para correção. **Esc** cancela.

![Seletor de projetos com subpastas em uma janela Linux](docs/abrir-projeto-0.21.png)

### Criar outra tarefa

Use **Configurar tarefa** no projeto vazio ou **Nova tarefa** na lateral para abrir o mesmo formulário. Você pode escolher outra pasta sem perder o texto digitado. A pasta nova entra na lista de projetos após a confirmação. O nome é opcional. Escolha o agente e, se houver mais de um perfil instalado, o perfil de execução. **Conversa** abre o chat do Clodagy. **Terminal** abre a interface da CLI. Quando a instalação oferece retomada, o modo Terminal permite escolher uma conversa anterior na própria CLI. **Enter** no campo de nome confirma a escolha. **Esc** fecha primeiro o seletor aberto e depois o formulário. Cancelar descarta as escolhas feitas nessa janela.

Marque **Usar branch e pasta próprias** para criar uma Git worktree a partir do commit atual do projeto. A tarefa começa com os arquivos desse commit. O chat, os terminais da tarefa, as subtarefas delegadas e o painel **Alterações** usam essa worktree. A opção exige um repositório Git com pelo menos um commit.

O Clodagy cria a branch com o prefixo `clodagy/` e guarda a worktree na pasta `worktrees` dentro do diretório de configuração. O menu **···** da conversa mostra o caminho e o nome da branch criada. A pasta e a branch ficam no Git ao fechar a tarefa ou sair do aplicativo. Ao reabrir o Clodagy, uma tarefa salva continua na mesma pasta.

![Criação de uma tarefa com o perfil claude-empresa](docs/chat/nova-tarefa-0.13.png)

O teste gráfico exercita a escolha do perfil, o cancelamento, a confirmação pelo teclado e a retomada no terminal em 500 × 430 com CLIs locais de teste.

```sh
xvfb-run -a -s '-screen 0 1500x950x24' python3 scripts/validate_chat.py --new-task
```

### Agentes locais

A tela reúne instalações por ferramenta e lista cada perfil individualmente. Busque pelo nome, pelo perfil ou pelo caminho do executável. Os filtros **Disponíveis** e **Indisponíveis** ajudam a localizar o que pode ser usado ou precisa de diagnóstico. A disponibilidade descreve a instalação local. O login continua a cargo da CLI.

Abra **Detalhes** para consultar e copiar o caminho do executável, ver o destino de um link e ler o diagnóstico. Use **Verificar novamente** depois de alterar a instalação. **Cadastrar CLI** abre o cadastro de um executável local. Os argumentos opcionais formam uma lista JSON, como `["--profile", "trabalho local"]`. Cada item é um argumento, inclusive quando contém espaços. Para editar ou remover um cadastro, abra **Detalhes** no perfil correspondente.

![Catálogo nativo com quatro ferramentas e seis perfis realmente detectados](docs/agentes-0.19.png)

A organização dos provedores e os detalhes expansíveis tomam como referência as telas de configuração do T3 Code e do Orca. [T3 Code](https://github.com/pingdotgg/t3code/blob/main/docs/user/providers-acp.md) · [Orca](https://github.com/stablyai/orca/blob/main/docs/site/content/docs/agents/supported.mdx).

O aplicativo procura Claude Code (`claude`), Codex CLI (`codex`), Antigravity CLI (`agy`), OpenCode (`opencode`) e Grok Build (`grok`). Cada candidato depende da instalação encontrada no computador em execução. O cadastro manual aceita executáveis de outras ferramentas e dispensa sondagem de versão. A CLI recebe o ambiente do processo, inclusive as configurações oficiais de login, proxies e agentes SSH. A descoberta complementa o PATH do desktop com caminhos conhecidos de instalações por usuário, NVM, fnm, Volta, asdf, mise e Bun. Configurações personalizadas de shell podem exigir iniciar o Clodagy a partir do terminal ou cadastrar o caminho absoluto.

## Perfis locais

Para usar o **Grok Build**, execute `grok login` no seu shell e escolha **Nova tarefa → Grok Build → Iniciar conversa**. A CLI precisa oferecer `grok agent stdio`. Se só aparecer o terminal, confira a versão e a ajuda da CLI. [Instalação, testes e limites](docs/GROK-BUILD.md)

Para conversar com o OpenCode, escolha **Nova tarefa → OpenCode → Conversa**. O Clodagy verifica a ajuda do executável e negocia o protocolo pelo comando local `opencode acp`. Você pode aprovar ou recusar uma operação, interromper um turno e escolher um modelo quando a CLI oferece esse recurso. Ao reabrir, o próximo envio tenta carregar a sessão se a instalação anunciar suporte. O terminal oficial permite concluir o login e usar instalações com outro conjunto de recursos. [Conversa no Clodagy](docs/CONVERSA.md) · [ACP no OpenCode](https://opencode.ai/docs/cli/acp/)

O seletor de novas sessões mostra os perfis disponíveis por ferramenta. Por exemplo, escolher `claude-empresa` executa o próprio comando instalado. Com uma tarefa aberta, **Trocar agente…** escolhe outro perfil para a mesma aba. O nome do perfil acompanha a sessão. Consulte [os formatos reconhecidos e a validação da versão 0.2.0](docs/PERFIS.md).

## Continuar uma tarefa com outro agente

Para usar `claude-empresa` como chatbot, selecione **Claude Code → claude-empresa → Iniciar conversa**. Na primeira mensagem, confirme a pasta em que a CLI vai trabalhar. As respostas, perguntas compatíveis e solicitações de permissão aparecem na própria conversa. Quando o Claude informar que o limite foi atingido e houver um Codex disponível, **Continuar com Codex** abre **Continuar tarefa em outro perfil**. Você também pode abrir a janela pelo seletor de perfil ou por **Ctrl+Alt+G**. O resumo usa trechos da conversa e pode incluir decisões, restrições, testes, arquivos e pendências mencionados. Confira qual conta está ativa no destino antes de compartilhar. Em **Personalizar**, você pode remover informações do resumo e das decisões, acrescentar orientações, selecionar mensagens e incluir o diff local dos arquivos rastreados. Desmarcar uma mensagem remove apenas o trecho adicional. **Revisar envio** mostra o texto completo. **Compartilhar e continuar** inicia o destino na mesma tarefa, sem reenviar anexos. Em trocas seguintes, o resumo automático usa o texto aprovado e o histórico local posterior à última troca. A pasta do projeto fica acessível ao agente escolhido conforme suas permissões.

No terminal de `claude-empresa`, use **Trocar agente…** e escolha um perfil compatível. Para incluir contexto, clique em **Incluir trecho do terminal anterior**, revise o texto e clique em **Enviar trecho para** o destino. O Clodagy envia o trecho diretamente pelo protocolo local. O botão **Terminais da tarefa** permite voltar ao processo anterior. Para continuar em outro terminal interativo, a opção **Continuar no terminal** mantém o fluxo de colagem revisada.

O histórico de mensagens é salvo localmente por tarefa, inclusive trechos do terminal que você enviar à conversa. Cada provedor controla sua própria autenticação, limites e acesso. O aplicativo aguarda sua escolha para compartilhar o contexto. [Conversa nativa, permissões e validação](docs/CONVERSA.md)

## Terminal e conversas

| Interação | Como usar |
| --- | --- |
| Selecionar texto | Arrastar com o mouse. Segure Shift quando a CLI capturar o mouse. |
| Copiar | Ctrl+Shift+C ou **Ações → Copiar seleção**. |
| Colar | Ctrl+V, Ctrl+Shift+V ou **Ações → Colar**. O aplicativo respeita o modo de colagem delimitada da CLI. |
| Interromper | Ctrl+C é encaminhado ao PTY, inclusive quando há texto selecionado. |
| Histórico | Roda do mouse ou Shift+PageUp / Shift+PageDown. |
| Login | Siga o fluxo da própria CLI. Para um endereço exibido como texto, selecione o URL completo e escolha **Ações → Abrir URL selecionado no navegador**. |
| Conversa anterior | **Retomar conversa…** abre o seletor oficial em um novo processo quando a ajuda da versão encontrada confirma o recurso de Codex ou Claude. A escolha da conversa pertence à CLI. |

Em **Preferências**, escolha **Escuro** ou **Claro** em **Aparência**. O cartão **Terminal** mostra uma amostra que acompanha o tamanho da fonte e permite definir de 0 a 10.000 linhas de histórico para novas sessões. Clique no valor ao lado do controle para digitar um número exato. O cartão **Teclado** lista os atalhos por **Área de trabalho**, **Conversa** e **Terminal** e permite ativar ou desativar os comandos do aplicativo com **Ctrl+Alt**. As escolhas são salvas automaticamente.

![Preferências do Clodagy em uma janela Linux](docs/preferencias-0.20.png)

A organização é salva em `$XDG_CONFIG_HOME/clodagy/workspace.json`, com fallback para `~/.config/clodagy/workspace.json`. Para abrir uma segunda organização independente, defina `CLODAGY_CONFIG_DIR` com um caminho absoluto. Essa opção é exclusiva do Clodagy. O arquivo contém projetos, preferências, cadastros, argumentos e a árvore de painéis com a aba selecionada. Evite colocar credenciais nos argumentos cadastrados. Use a autenticação oficial da ferramenta. O Clodagy não grava a saída do terminal nem as variáveis do ambiente.

A gravação mantém a versão anterior em `workspace.json.bak`, na mesma pasta. Os dois arquivos contêm dados locais legíveis pelo seu usuário. Se o principal estiver ausente ou contiver JSON inválido e a cópia for válida, o Clodagy recupera a cópia e avisa na janela. O original inválido fica em `workspace.corrompido.N.json`. Um formato de arquivo futuro interrompe a abertura para proteger os dados daquela versão.

A pasta de um novo perfil é criada com acesso restrito ao usuário. Um salvamento normal substitui a cópia anterior. Os arquivos de recuperação numerados ficam no disco até você removê-los. Antes de apagá-los, feche o Clodagy e confira se os dados foram recuperados. A atualização preserva as permissões das pastas e dos arquivos antigos que não forem substituídos.

Na 0.59.0, se o arquivo principal desaparecer ou for corrompido enquanto a janela está aberta, a próxima gravação preserva o último backup válido. Em **Tarefas**, clicar em uma área vazia já não regrava todo o histórico. Alterações na aba selecionada, no foco ou nas divisórias continuam salvas, assim como os rascunhos.

Se o aplicativo for encerrado durante um turno, a reabertura marca a execução registrada como interrompida. Confira as alterações na pasta antes de retomar. Nenhuma mensagem é reenviada automaticamente. A recuperação alcança a última gravação disponível e pode perder edições ou respostas parciais que ainda estavam em memória.

Ao sair, os processos dos terminais comuns são encerrados. Ao reabrir, esses terminais mostram **Aba restaurada · sem processo** e as conversas exibem as mensagens salvas. **Iniciar novo processo nesta aba** cria outra execução de terminal. O chat usa a retomada oferecida por cada CLI. [Retomada por ferramenta](docs/CONVERSA.md)

### Manter um terminal em execução ao sair

Com `tmux` instalado no Linux, escolha **Nova tarefa → Terminal → Manter terminal ao sair**. **Desconectar** solta a interface e mantém a CLI rodando. Abra **Preferências → Terminal → Terminais persistentes** ou pressione **Ctrl+Alt+S** para encontrar a sessão e usar **Reconectar**. O inventário também permite recuperar um terminal cuja tarefa perdeu o vínculo. **Encerrar sessão…** pede confirmação e finaliza os programas daquele painel. Depois, **Remover registro** limpa a entrada encerrada. Cada configuração do Clodagy usa seus próprios soquetes tmux. [Sessões no tmux](https://github.com/tmux/tmux/wiki/Getting-Started)

## Testes gráficos de navegação

Use uma compilação release e um display X11 de testes com xdotool e Pillow. Os comandos abaixo usam configurações temporárias e CLIs simuladas. O primeiro verifica a troca de projeto, a busca por branch, a resposta única e o envio do rascunho original nos temas claro e escuro. O segundo mede 40 trocas de aba após quatro trocas de aquecimento, com dois tamanhos de histórico. O tempo inclui o acionamento pelo xdotool e a leitura da tela.

```sh
xvfb-run -a -s '-screen 0 1500x950x24' python3 scripts/validate_navigation.py --out /tmp/clodagy-navegacao
xvfb-run -a -s '-screen 0 1500x950x24' python3 scripts/measure_tabs.py --out /tmp/clodagy-abas.json
xvfb-run -a -s '-screen 0 1500x950x24' python3 scripts/measure_tabs.py --long-history --out /tmp/clodagy-historico.json
xvfb-run -a -s '-screen 0 1500x950x24' python3 scripts/validate_crash.py
xvfb-run -a -s '-screen 0 1500x950x24' python3 scripts/validate_preview.py --measure-hidden --out /tmp/clodagy-preview
xvfb-run -a -s '-screen 0 1500x950x24' python3 scripts/validate_linux.py --out /tmp/clodagy-escuro
xvfb-run -a -s '-screen 0 1500x950x24' python3 scripts/validate_linux.py --light --out /tmp/clodagy-claro
```

Os ensaios específicos desta etapa exercitam o mesmo PTY em dois tamanhos, a confirmação de URL, a fila com cancelamento e a revisão de uma linha modificada durante a edição.

```sh
xvfb-run -a -s '-screen 0 1500x950x24' python3 scripts/validate_terminal.py
xvfb-run -a -s '-screen 0 1500x950x24' python3 scripts/validate_queue.py
xvfb-run -a -s '-screen 0 1500x950x24' python3 scripts/validate_queue.py --light
xvfb-run -a -s '-screen 0 1500x950x24' python3 scripts/validate_review.py
xvfb-run -a -s '-screen 0 1500x950x24' python3 scripts/validate_review.py --overlap
```

Para exercitar a comparação, as decisões do OpenCode e a reconexão ao mesmo processo, execute os ensaios abaixo. O último usa o tmux instalado e aceita `--tmux /caminho/para/tmux`.

```sh
xvfb-run -a -s '-screen 0 1500x950x24' python3 scripts/validate_comparison.py
xvfb-run -a -s '-screen 0 1500x950x24' python3 scripts/validate_comparison.py --evidence
xvfb-run -a -s '-screen 0 1500x950x24' python3 scripts/validate_opencode.py
xvfb-run -a -s '-screen 0 1500x950x24' python3 scripts/validate_persistence.py
```

Para conferir os fluxos do Painel e do Git, instale também Git e xclip no ambiente de testes. O ensaio usa um repositório descartável. Os casos de pipeline executam uma CLI de teste local.

```sh
xvfb-run -a -s '-screen 0 1500x1000x24' python3 scripts/validate_phase8.py --out /tmp/clodagy-fase8
xvfb-run -a -s '-screen 0 1500x1000x24' python3 scripts/validate_phase8.py --light --out /tmp/clodagy-fase8
for caso in pipeline pipeline-cancel pipeline-restart
do
    xvfb-run -a -s '-screen 0 1500x1000x24' python3 scripts/validate_teams.py --case "$caso"
done
```

Com o Chrome ou Chromium instalado, `scripts/validate_preview.py` usa o mesmo display X11 de teste para abrir uma página de loopback, redimensionar a janela e conferir o rascunho. O perfil temporário do navegador é privado e o supervisor o remove ao encerrar o preview.

### Validar o Clodagy Mobile

Com a versão de produção compilada, use `python3 -B scripts/validate_mobile.py --out /tmp/clodagy-mobile`. O teste usa Xvfb, xdotool, Node.js e o módulo Playwright com Chromium. Ele cria uma pasta de usuário temporária, uma CLI simulada e um servidor local. Para testar as decisões de equipe e a supervisão de lotes no navegador, execute também `python3 -B scripts/validate_team_mobile.py --out /tmp/clodagy-equipes-mobile`. Para validar a revisão de skills e as opções de execução, siga os [testes da versão 0.57.0](docs/VALIDACAO-0.57.0.md).

### Validar a integração de Equipes

No Linux, com o executável de produção, Python 3.11 ou superior, Pillow, Xvfb, xdotool, xclip, Git, Node.js e Playwright com Chromium, rode a suíte abaixo. Ela cria um diretório por execução, guarda capturas e logs individuais e registra o SHA-256 e o resultado de cada cenário em `resumo.json`. Ajuste `--jobs` para limitar o número de sessões simultâneas. O teste de formatação no navegador usa respostas locais simuladas.

```sh
python3 -B scripts/validate_consolidation.py --out /tmp/clodagy-integracao --jobs 2
CLODAGY_TEST_OUT=/tmp/clodagy-mensagens node scripts/validate_mobile_messages.cjs
```

### Concorrência e estabilidade

Execute os ensaios na raiz do código-fonte, com uma compilação release. Nos três primeiros, quatro processos de teste trabalham ao mesmo tempo em dois projetos. O caso `stalled` congela apenas a CLI simulada de uma etapa e testa o cancelamento pela interface. O quarto usa os executáveis `codex` e `claude` encontrados no `PATH`, perfis temporários e respostas HTTP simuladas em `127.0.0.1`. Esse teste usa um espaço de rede Linux com apenas a interface local. Para criá-lo, o script usa `unshare` e `ip` e precisa de permissão para criar namespaces de usuário e rede. Também pode precisar de `zstd` para ler requisições comprimidas.

```sh
xvfb-run -a -s '-screen 0 1500x1000x24' python3 scripts/validate_concurrency.py --case failure
xvfb-run -a -s '-screen 0 1500x1000x24' python3 scripts/validate_concurrency.py --case interrupt
xvfb-run -a -s '-screen 0 1500x1000x24' python3 scripts/validate_concurrency.py --case stalled
xvfb-run -a -s '-screen 0 1500x1000x24' python3 scripts/validate_installed_clis.py --out /tmp/clodagy-clis
xvfb-run -a -s '-screen 0 1500x1000x24' python3 scripts/measure_workspace_saves.py --out /tmp/clodagy-gravacoes.json
python3 -B scripts/measure_mobile.py --out /tmp/clodagy-painel-movel.json
LP_NUM_THREADS=2 xvfb-run -a -s '-screen 0 1500x1000x24' python3 scripts/measure_stability.py --seconds 300 --idle-seconds 10 --out /tmp/clodagy-estabilidade.json
```

O teste de gravações compara cliques sem alterações com uma troca de aba e uma edição de rascunho. O teste móvel mede 100 consultas HTTP locais com 720 tarefas e 128 salas. O último comando mede CPU, memória, descritores e threads do Clodagy durante a navegação e em repouso em 24 projetos. O arquivo parcial tem `status` igual a `running`. Considere concluídos apenas os relatórios com `completed`. Veja [a comparação com a versão anterior e os limites dos ensaios](docs/VALIDACAO-0.59.0.md). Para medir duas rodadas de quatro conversas simultâneas, use o [ensaio de carga com CLIs simuladas](docs/VALIDACAO-0.47.1.md). As [medições da versão 0.35.0](docs/VALIDACAO-0.35.0.md) continuam disponíveis.

## Instalação no Linux x86-64

Escolha o pacote Debian ou a versão portátil. Os dois incluem o Clodagy, o ai-memory 3.7.8 para a memória das tarefas, um guia de instalação e o relatório de validação. A cópia do ai-memory que acompanha o Clodagy é atualizada junto com o pacote. As CLIs e suas credenciais ficam sob seu controle. Baixe o pacote e o `SHA256SUMS` do mesmo lançamento e confira se o pacote escolhido aparece com `OK` ao rodar o comando na pasta dos downloads. Os comandos abaixo usam a versão 0.65.0. [Lançamentos no GitHub](https://github.com/vncs2012/clodagy/releases)

```sh
sha256sum -c --ignore-missing SHA256SUMS
```

### Pacote Debian para Ubuntu

O pacote inclui o ícone e a entrada no menu de aplicativos. Para instalar ou atualizar uma instalação feita pelo APT, execute

```sh
sudo apt install ./clodagy_0.65.0_amd64.deb
/usr/bin/clodagy
```

Se você já instalou uma cópia manual em `~/.local/bin`, essa cópia ou o atalho pessoal pode ter precedência. Confira a versão com `clodagy --help` e o caminho com `command -v clodagy`. Para remover o pacote, use `sudo apt remove clodagy`. As configurações pessoais permanecem na sua pasta de usuário.

### Versão portátil

```sh
tar -xzf clodagy-0.65.0-linux-x86_64.tar.gz
./clodagy-0.65.0-linux-x86_64/clodagy
```

Para adicionar a versão portátil ao menu de aplicativos, execute estes comandos dentro da pasta extraída. O menu precisa encontrar `clodagy` no `PATH` da sessão gráfica.

```sh
install -Dm755 clodagy "$HOME/.local/bin/clodagy"
install -Dm755 lib/clodagy/ai-memory "$HOME/.local/lib/clodagy/ai-memory"
install -Dm644 lib/clodagy/ai-memory.LICENSE "$HOME/.local/lib/clodagy/ai-memory.LICENSE"
install -Dm644 assets/clodagy.png "${XDG_DATA_HOME:-$HOME/.local/share}/icons/clodagy.png"
install -Dm644 assets/clodagy.desktop "${XDG_DATA_HOME:-$HOME/.local/share}/applications/clodagy.desktop"
```

## Desenvolvimento e distribuição

O ambiente validado usa Linux x86-64 com procfs, PTYs Unix, pidfd e OpenGL. Os ensaios gráficos usaram Xvfb para X11 e Weston para Wayland. O computador de desenvolvimento precisa de Cargo, do toolchain Rust fixado em `rust-toolchain.toml`, de um linker C e de pkg-config. A primeira resolução de dependências requer acesso ao crates.io. As dependências são do aplicativo. A descoberta e a abertura de sessões não instalam agentes.

```sh
cargo build --locked
cargo run --locked -- /caminho/do/projeto
cargo test --locked --release
cargo build --locked --release
```

O executável independente fica em `target/release/clodagy`. Para análise estática, instale os componentes rustfmt e clippy do mesmo toolchain e execute os comandos abaixo.

```sh
cargo fmt --all -- --check
cargo clippy --locked --release --all-targets -- -D warnings
```

Para gerar o pacote portátil em `dist/`, execute `./scripts/package-linux.sh`. O script baixa com curl o arquivo oficial do ai-memory e confere o SHA-256 da versão fixada. Para empacotar com um arquivo oficial já baixado, defina `CLODAGY_AI_MEMORY_ARCHIVE` com o caminho do `.tar.gz`. A opção `--deb` gera também o pacote Debian e requer dpkg-deb e binutils. Para usar o preview embutido, instale o Chrome ou Chromium.

### Compilar para glibc 2.35

Os dois pacotes da versão 0.60.5 foram vinculados com as bibliotecas do Ubuntu 22.04 para Linux x86-64. A compilação local comum usa as bibliotecas do computador de desenvolvimento e pode exigir uma versão mais recente da glibc.

Em um ambiente de desenvolvimento Ubuntu x86-64 com APT, chaveiro de distribuição, dpkg, GCC e binutils, os comandos abaixo reproduzem a vinculação do pacote. O primeiro baixa e extrai os pacotes oficiais em uma pasta nova. Os índices são verificados pelo APT. As bibliotecas de execução continuam a cargo do sistema do usuário.

```sh
./scripts/prepare-linux-sysroot.sh "$PWD/target/jammy"
CLODAGY_SYSROOT="$PWD/target/jammy" ./scripts/package-linux.sh --deb
```

Para compilar novamente, reutilize a pasta no segundo comando. O script de compilação confere o maior símbolo da glibc, rejeita caminhos de carga embutidos e inicia a ajuda do Clodagy com o carregador da versão 2.35.

Para validar pacotes com relatório `docs/VALIDACAO-<versão>.md`, execute o comando abaixo sem sudo e ajuste os nomes à versão correspondente. Ele usa `fakeroot`, `dpkg`, `desktop-file-validate` e as informações das bibliotecas já instaladas no computador. A instalação, a reinstalação e a remoção usam uma raiz e um banco dpkg temporários.

```sh
python3 scripts/validate_distribution.py dist/clodagy_0.65.0_amd64.deb dist/clodagy-0.65.0-linux-x86_64.tar.gz
```

Para testar a atualização, acrescente `--upgrade-from` com o caminho de um pacote local de versão anterior. O teste instala essa versão primeiro e confere o executável, a versão registrada no dpkg e a preservação do perfil de teste a cada troca. Use apenas pacotes do projeto gerados localmente e sem scripts de manutenção.

```sh
python3 scripts/validate_distribution.py --upgrade-from dist/clodagy_0.64.3_amd64.deb \
  dist/clodagy_0.65.0_amd64.deb dist/clodagy-0.65.0-linux-x86_64.tar.gz
```

## Arquitetura

| Responsabilidade | Implementação |
| --- | --- |
| Interface | `src/ui/`. Eframe/egui 0.31.1, renderer Glow e egui_dock 0.16.0. O seletor de pastas lê o sistema de arquivos em uma thread e apresenta as entradas na própria janela. |
| Projetos e organização | `src/workspace.rs`. IDs estáveis de sessão, diretórios canônicos, abas, divisão e proporções dos painéis. A árvore visual guarda IDs. |
| Instalações | `src/agents.rs`. Pesquisa local, validação de arquivo e link, sondagem de candidatos com `--version` e, quando pertinente, `--help`. A ajuda tem limite de 128 KiB, a versão de 8 KiB e cada leitura tem prazo de três segundos. |
| Ciclo de processos | `src/process.rs`. Um supervisor Linux por sessão usa `PR_SET_CHILD_SUBREAPER`. Ele inicia diretamente o executável com argv separado, estabelece o terminal controlador e observa o processo com pidfd e o aplicativo por um pipe. Ao sair, recolhe os descendentes adotados, inclusive os que mudaram de grupo. O encerramento começa com SIGTERM e usa SIGKILL depois de 400 ms para filhos persistentes. |
| Sessões e emulação | `src/session.rs`. Um worker por sessão multiplexa entrada, saída, mudança de tamanho e encerramento via poll. O Alacritty Terminal 0.25.1 interpreta ANSI/VT, tela alternativa, seleção, cores e histórico. A fila de entrada aceita 1 MiB. Sob saturação, uma nova entrada é recusada por inteiro com diagnóstico. A saída usa leituras ordenadas de até 16 KiB e contrapressão do PTY. |
| Apresentação do terminal | `src/terminal.rs` e `src/palette.rs`. A janela desenha trechos de atributos iguais das linhas visíveis. Os painéis ocultos continuam processando a saída. A notificação de apresentação tem atraso de 40 ms para agrupar atualizações, sem temporizador de renderização em repouso. |
| Conversa nativa | `src/chat/` e `src/ui/conversation.rs`. Protocolos locais por stdio (stream-json de Claude Code e JSON-RPC para Codex, Antigravity, OpenCode e Grok Build), uma conexão por tarefa e perfil em uso, histórico de mensagens da tarefa e decisões de permissão explícitas. |
| Persistência | `src/storage.rs`. Escrita atômica por substituição, sincronização em disco, permissões 0600 e uma thread que consolida gravações pendentes. Um bloqueio por diretório de configuração evita gravações concorrentes de duas instâncias. |
| Testes e desempenho | Testes Rust dos contratos de layout, descoberta e teclado. `scripts/validate_linux.py` dirige a janela X11 por eventos reais e lê PSS e CPU no procfs. `scripts/terminal_fixture.py` é um programa local exclusivo de teste. |

A organização por projeto e o trabalho em terminais lado a lado seguem as referências T3 Code e Orca. ZapFast e Spotifast orientaram a escolha de um executável nativo e de módulos pequenos. Os módulos fastframe de fontes, tema, bandeja e ciclo de vida foram avaliados. No MVP, as fontes e os temas do egui atendem ao português, e o aplicativo fecha suas sessões ao sair. A composição final dispensa fastframe. [T3 Code](https://github.com/pingdotgg/t3code) · [Orca](https://github.com/stablyai/orca/blob/main/docs/site/content/docs/terminal.mdx) · [fastframe](https://fastframe.dev/what-is-fastframe/)

O `egui_term` publicado combina egui 0.31 e Alacritty 0.25, mas seu backend parte de uma configuração fixa, clona a grade e cria um canal sem limite. A integração direta dá acesso ao histórico configurável e ao supervisor. Há um único PTY por sessão e a interpretação VT vem da biblioteca. [Código do egui_term](https://docs.rs/egui_term/0.1.0/src/egui_term/backend/mod.rs.html) · [Alacritty Terminal](https://github.com/alacritty/alacritty/tree/master/alacritty_terminal)

Consulte os [resultados da versão 0.60.5](docs/VALIDACAO-0.60.5.md) para ver os cenários e suas limitações. As [medições iniciais do projeto](docs/VALIDACAO.md) continuam disponíveis para consulta.
