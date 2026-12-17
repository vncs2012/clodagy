# Atividade no chat do Clodagy 0.7.0

Abra uma conversa e clique em **Skills** no compositor. O Codex consulta o catálogo do projeto e do perfil por `skills/list`. O Claude Code pede a confirmação da pasta antes da consulta e anuncia skills e comandos de barra. A consulta pode ser feita antes da primeira mensagem. Busque pelo nome ou descrição, escolha a skill e confira a seleção acima do rascunho. O botão × remove a seleção. **Enviar** e **Ctrl+Enter** enviam o pedido para a CLI local. O Codex recebe o nome e caminho da skill no formato de entrada nativo da ferramenta.

As ações aparecem junto da resposta, na ordem em que a CLI as inicia. A mesma linha muda de estado quando a conclusão chega. Clique na linha para expandir o detalhe disponível. O compositor permite preparar o próximo rascunho enquanto o agente trabalha. Os pedidos compatíveis de permissão continuam na conversa.

Quando a CLI identifica um subagente, a conversa ganha um indicador no canto superior direito. Clique nele para ver o nome e o estado individual. O contador de ativos considera os estados de início e execução. Depois do trabalho, o menu permite consultar o último estado reportado durante a conexão. Um subagente identificado do Codex também pode emitir eventos de comandos para a linha do tempo. Cada painel acompanha sua própria conexão.

A linha do tempo mantém até 64 operações em memória por conversa e limita o detalhe de cada operação a 260 caracteres. Esses detalhes são transitórios. Ao reabrir a janela, o Clodagy restaura as mensagens e a organização. O ai-memory recebe o histórico textual da tarefa. O caminho e a descrição das skills vêm do catálogo fornecido pela CLI. No Antigravity, o chat mostra as atividades anunciadas pelo ACP. O seletor de skills e o indicador de subagentes foram desenvolvidos para os protocolos do Codex e do Claude.

## Ensaio em janela nativa

Em 1 de dezembro de 2026, a build Linux x86_64 abriu o Codex CLI 0.172.0 em uma pasta dedicada com cópias dos dois relatórios reais de desempenho da versão anterior. Uma skill de projeto chamada `analisar-pss` orientou a leitura dos relatórios em MiB. A skill foi selecionada no compositor antes do primeiro envio.

O pedido solicitou a comparação de dois chats Codex com uma rajada de saída de terminal e a conferência independente desse segundo cenário. O Codex iniciou o subagente `/root/terminal`. A janela mostrou **1 subagente ativo**, seu nome no menu e seus comandos junto dos comandos do agente principal. O subagente terminou e o indicador de atividade foi atualizado. A resposta conferiu com os dois arquivos de entrada.

| Cenário | PSS do aplicativo | PSS das CLIs | PSS total |
| --- | ---: | ---: | ---: |
| Dois chats Codex após a troca | 52,16 MiB | 1.659,54 MiB | 1.711,69 MiB |
| Rajada de saída em quatro terminais | 73,91 MiB | 26,33 MiB | 100,24 MiB |

As capturas são da janela durante esse ensaio. [Escolher skill](escolher-skill.png) · [Subagente durante a execução](subagente-ativo.png) · [Resposta final](resultado.png) · [Dados de chat](../memoria/medicoes-chat.json) · [Dados de terminal](../memoria/medicoes-terminal.json)

Também verificamos que o catálogo de inicialização do perfil instalado `claude-empresa` anuncia a skill de projeto antes de enviar uma mensagem. A delegação ao vivo desta versão foi exercitada com Codex. Os testes de protocolo do Claude cobrem início e fim de tarefas de subagente, exclusão de tarefas de shell e eventos atrasados de uma execução anterior. [Eventos de tarefas do Claude Code](https://code.claude.com/docs/en/agent-sdk/typescript#sdktaskstartedmessage)

Para reproduzir, coloque cópias dos dois JSONs acima em um projeto e crie `.agents/skills/analisar-pss/SKILL.md` com o conteúdo abaixo. Escolha **Codex → Iniciar conversa → Skills → analisar-pss**. Peça ao Codex que compare os dois cenários, delegue a conferência do terminal a um subagente e aguarde o resultado. A CLI precisa estar instalada, autenticada e ter a ferramenta de delegação disponível.

```markdown
---
name: analisar-pss
description: Conferir memória proporcional e CPU nos relatórios do Clodagy.
---
Leia os relatórios JSON usando o terminal. Compare o PSS do aplicativo e das CLIs em MiB. Identifique o cenário e responda em português.
```
