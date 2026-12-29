# A primeira tarefa na Oficina

O projeto, os nomes e a conversa são fictícios. A interface é o aplicativo Linux em execução. O perfil `codex-simulado` reproduz o protocolo de uma CLI. O teste Python e a leitura do Git ocorrem na pasta descartável.

## Demonstração em 75 segundos

| Tempo | Ação na tela | Narração sugerida |
|---|---|---|
| 0–9 s | Abra o projeto Oficina. Selecione **codex-simulado**, **Configurar tarefa** e o nome **Corrigir a busca de clientes**. | “Esta é uma simulação local. Escolho o perfil e confiro a pasta antes de começar.” |
| 9–18 s | Escolha **Iniciar conversa**, escreva o pedido abaixo e envie. | “Quero encontrar as duas grafias de Ana e manter os nomes cadastrados.” |
| 18–27 s | Leia o comando, abra **Ver pedido completo**, volte com **Esc** e clique em **Recusar**. | “O agente quer rodar um teste. Vou conferir o comando e a pasta. Desta vez, vou recusar.” |
| 27–38 s | Peça o teste novamente. No novo pedido, clique em **Permitir uma vez**. | “A recusa encerrou aquele pedido. Agora autorizo uma execução. O teste reproduz a falha e o agente ajusta a comparação.” |
| 38–49 s | Abra **Alterações**, use **Ampliar** e volte com **Esc**. | “O Git mostra a mudança em clientes.py. A busca ignora maiúsculas, mas devolve os nomes originais.” |
| 49–60 s | Peça para repetir o teste. Confira e autorize o novo pedido. | “A nova execução pede outra decisão. O teste passa com Ana, ANA e a busca vazia.” |
| 60–75 s | Escreva “Retome e confira a busca.”, reabra a mesma Oficina e envie o rascunho. | “A tarefa reabre com o histórico e o texto que eu ainda não tinha enviado. Posso continuar daqui.” |

**Pedido da demonstração**

> Corrija a busca de clientes. Ao buscar “ana”, quero encontrar “Ana” e “ANA”.
> Preserve os nomes originais e a busca vazia.

## Capturas da interface

### Primeira mensagem

Selecione o perfil e clique em **Configurar tarefa**. Confira o projeto e escolha **Conversa** ou **Terminal**. O nome da tarefa é opcional.

Se o nome do perfil ou o caminho da pasta for comprido, o Clodagy mostra o começo e o fim. Passe o ponteiro sobre o campo para conferir o texto completo. Abra a lista **Perfil** para comparar os nomes antes de iniciar. Em telas largas, o resumo à direita também mostra a pasta e o perfil.

![Nova tarefa com a pasta da Oficina e o perfil simulado](trilha/nova-grande.png)

Escolha **Iniciar conversa** e escreva o pedido. **Ctrl+Enter** envia a mensagem.

![Tarefa aberta com o pedido em duas linhas, no tema escuro](trilha/mensagem.png)

### Permissão

Em uma janela larga, o pedido aparece ao lado da conversa. Com menos espaço, fica acima do campo da mensagem. **Detalhes** ou **Ver pedido completo** permite inspecionar os dados antes de responder. Você pode escrever um rascunho enquanto decide. O envio fica bloqueado até a decisão.

**Permitir uma vez** vale para o comando apresentado. **Recusar** nega essa ação. **Cancelar pedido** e **Interromper tarefa** são ações separadas. As opções disponíveis dependem da CLI.

![Decisão sobre o teste de busca na pasta Oficina, no tema escuro](trilha/permissao.png)

### Revisão Git

Abra **Alterações** para conferir o arquivo ao lado da conversa. **Ampliar** dá mais espaço ao diff. Em uma janela pequena, **← Conversa** retorna à tarefa. A lista pode incluir edições de outras origens na mesma pasta.

![Comparação de clientes.py na revisão Git, no tema claro](trilha/revisao-grande-claro.png)

### Equipe em andamento

Abra **Equipes** com **Ctrl+Alt+E**. Na sala de exemplo [Bugnaldo](../../examples/teams/README.md), o **Resumo** identifica a Triagem aguardando autorização e mostra as quatro etapas seguintes. **Revisar pedido** abre a conversa responsável. Inspecionar o comando, liberar uma etapa e autorizar a execução são ações separadas.

![Resumo da sala Bugnaldo com o pedido da Triagem e as cinco etapas no tema claro](trilha/rodada5-claro.png)

Em **Quadro**, a coluna **Sua decisão** reúne bloqueios e revisões. Abra **Decisões** para consultar o pedido e **Fluxo** para ver as dependências. Na janela mínima, abra **Sala e abas…** e role o quadro na horizontal. Em janelas maiores, **Ações da sala** reúne as opções da equipe.

Veja exemplos de salas com dados fictícios em [Quadro](trilha/quadro.png), [Fluxo](trilha/fluxo.png) e [Decisões](trilha/decisoes.png).

Em janelas baixas, passe o ponteiro sobre o título do cartão para ler a descrição completa. **Preparar rodada** abre o plano para revisão. Role até o fim para escolher **Iniciar rodada** ou **Descartar plano**. Ao descartar, a conversa confirma que nenhum agente foi iniciado.
