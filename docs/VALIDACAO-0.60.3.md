# Clodagy 0.60.3 · Finalizar e reabrir equipes

Em **Equipes → Visão geral**, procure a sala ou o fluxo pelo nome, projeto ou número. Clique em **Finalizar equipe** na linha correspondente.

![Opção Finalizar equipe em salas e fluxos](chat/finalizar-0.60.3/equipes.png)

Confira o projeto, o número e as tarefas abertas na confirmação. Uma sala **Arquivada** pode ter agentes em aberto mesmo depois que você finalizou a tarefa principal. Na imagem, só a tarefa do agente ainda precisa ser finalizada. **Cancelar** e **Esc** preservam a situação atual.

![Confirmação com a sala de origem e a tarefa em aberto](chat/finalizar-0.60.3/confirmar-sala.png)

A ação fica indisponível enquanto houver execução ativa, decisão pendente, plano em revisão, lote em andamento ou mensagens na fila das tarefas vinculadas. Aguarde o trabalho terminar ou resolva a pendência na conversa, no fluxo ou na fila. A finalização preserva o histórico, o quadro e os rascunhos. Ela não interrompe processos nem exclui a equipe da biblioteca.

## Como reabrir

A equipe finalizada sai da lista lateral. Em **Visão geral → Finalizadas**, abra **Conversa** para consultar o histórico ou use **Reabrir equipe**. O filtro **Todos** também inclui as finalizadas, no fim da lista.

![Filtro Finalizadas e botão Reabrir equipe](chat/finalizar-0.60.3/finalizadas.png)

O [cabeçalho da conversa](chat/finalizar-0.60.3/historico.png) também permite reabrir. A ação reabre a tarefa principal e recupera as tarefas ainda vinculadas que foram finalizadas junto com ela. Os agentes finalizados separadamente permanecem finalizados. Reabrir não envia mensagens nem executa outra rodada.

## Validação em 15 de dezembro de 2026

O cenário gráfico usou dois projetos temporários com salas de mesmo nome, uma sala arquivada e um fluxo concluído. As duas tarefas principais já estavam finalizadas e os dois agentes ainda tinham tarefas em aberto.

- Cancelar a confirmação preservou as tarefas. Finalizar em outro projeto manteve o projeto atual e o estado das demais equipes.
- Ao reiniciar, as duas equipes apareceram no filtro **Finalizadas**. A sala foi reaberta pela lista e o fluxo pelo cabeçalho. Foram conferidos o quadro, o rascunho, as mensagens não lidas, as 38 mensagens da conversa do fluxo e o agente previamente finalizado.
- Em outro teste, [uma sala e um fluxo do mesmo projeto](chat/finalizar-0.60.3/mesmo-projeto.png) usavam a mesma equipe. Finalizar a sala preservou a tarefa do fluxo. Reabri-la manteve encerradas as três tarefas que já tinham sido finalizadas individualmente. Uma mensagem aguardando decisão na fila do agente impediu a finalização.
- Os testes Rust cobriram agentes de apoio em dois níveis, tarefas sem vínculo com a equipe, mudança dos participantes durante a confirmação, mensagens na fila e decisões pendentes.
- Passaram os 564 testes Rust e os [65 cenários gráficos de integração](chat/finalizar-0.60.3/cenarios.json). O Clippy passou em desenvolvimento e produção, assim como a formatação e o Ruff nos scripts alterados. O executável testado usa glibc 2.35 e tem SHA-256 `8881a5346a316273c6feacb9584d6df2d8448960f846be1b3f6ff397fd3fe4f9`.

Para reproduzir, siga os [pré-requisitos da suíte de Equipes](../README.md#validar-a-integração-de-equipes) e execute o comando abaixo na raiz do projeto.

```sh
python3 -B scripts/validate_team_overview.py --finish --out /tmp/clodagy-finalizar
```
