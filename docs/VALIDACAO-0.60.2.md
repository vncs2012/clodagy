# Clodagy 0.60.2 · Continuar uma conversa no Fluxo completo

Na versão 0.60.1, a sala mostrava em sequência as mensagens de vários pedidos, mas cada rodada do **Fluxo completo** criava uma tarefa com uma sessão própria. Por isso o orquestrador podia pedir informações que já apareciam no chat da equipe.

## Como responder na mesma conversa

1. Em **Equipes**, abra a sala, escreva no campo **Continue a conversa…** e clique em **Revisar resposta**. O envio também funciona com uma menção como `@Orquestração pela skill`.
2. Confira o número e a quantidade de mensagens em **Continuar na conversa #…**. A opção já vem marcada quando a última tarefa é compatível.
3. Clique em **Continuar conversa**. Se o Claude solicitar a confirmação da pasta, confira o destino antes de escolher **Confiar e continuar**.

![Revisão da resposta com a tarefa que será retomada](chat/continuidade-0.60.2/retomar.png)

[Exemplo de retomada no Claude com a confirmação da pasta](chat/continuidade-0.60.2/revisao-claude.png)

A sala registra cada pedido como uma rodada para acompanhar atividade, consumo e resultados. **Abrir orquestrador** leva à tarefa da skill. É possível desmarcar a continuação na revisão para começar outro assunto em uma sessão separada. O histórico anterior continua disponível.

## Quando a versão anterior criou várias tarefas

Na primeira retomada de uma sala antiga, abra **Conferir trechos**. Se o conteúdo for útil, marque **Incluir trechos de conversas anteriores desta sala** antes de confirmar. Essa escolha é opcional. O texto enviado passa a fazer parte do histórico da sessão retomada.

![Prévia de pedidos e respostas anteriores em uma sala de teste](chat/continuidade-0.60.2/trechos.png)

A prévia considera as quatro rodadas arquivadas mais recentes. Só inclui pares de pedido e resposta disponíveis em conversas locais compatíveis que tenham exatamente duas mensagens. Usa até 768 bytes do pedido e 3 KiB da resposta, com indicação de corte quando necessário. A conversa retomada já contém seu próprio histórico. Nenhuma tarefa antiga é apagada ou mesclada.

A retomada exige a mesma sala e pasta, uma tarefa concluída e disponível, o mesmo perfil, modelo, esforço e definição da etapa. Execuções isoladas em worktree, SSH, cartões, etapas com liberação ou parecer e revisões independentes ficam de fora. A prévia informa quando uma nova conversa será aberta. Uma mudança de sessão entre a revisão e o envio exige conferir o pedido novamente. A continuação é confirmada no computador.

## Validação em 15 de dezembro de 2026

Os testes gráficos usam Xvfb, perfis temporários e CLIs simuladas. Eles verificam as mensagens entregues e a identidade da sessão. A qualidade da resposta de um modelo real depende do provedor e do contexto que ele mantém.

- A versão 0.60.1 abriu quatro tarefas para quatro pedidos em uma sala descartável. Ao abrir essa sala na 0.60.2, o quinto e o sexto pedidos chegaram à quarta tarefa. As três anteriores mantiveram suas mensagens. Apenas o quinto pedido incluiu os trechos históricos selecionados.
- Em uma sala com Claude Code, a reabertura usou `--resume` com o identificador anterior. **Esc** fechou a prévia e manteve a revisão aberta. **Abrir orquestrador** mostrou a tarefa correta em Tarefas.
- Com o Codex, três pedidos usaram o mesmo `threadId`, inclusive depois de reabrir. Os trechos antigos ficaram de fora por padrão. Ao desmarcar a continuação, o quarto pedido abriu outra tarefa em uma sessão diferente.
- Em duas salas com a mesma equipe, o mesmo projeto e o mesmo perfil, quatro pedidos alternados mantiveram uma tarefa e uma sessão por sala. Cada sessão recebeu somente os pedidos da sua sala.
- Os rascunhos da sala e da CLI permaneceram independentes. Os 560 testes Rust passaram, incluindo as verificações de troca de pasta, perfil, sala, tipo de execução e estado da tarefa. O Clippy passou nos dois perfis, assim como a formatação e o Ruff nos scripts alterados.
- Passaram os [64 cenários gráficos de integração](chat/continuidade-0.60.2/cenarios.json) no mesmo executável de produção para glibc 2.35. O SHA-256 foi `c6019ccae3187490d9436a4299141193194064b126dbe3557f5a6a88bc4aa096`.

Para reproduzir os cenários de continuação, siga os [pré-requisitos de Equipes](../README.md#validar-a-integração-de-equipes) e execute os dois comandos na raiz do projeto.

```sh
python3 -B scripts/validate_team_continuation.py --room --claude --out /tmp/clodagy-sala-claude
python3 -B scripts/validate_team_continuation.py --room --out /tmp/clodagy-sala-codex
```
