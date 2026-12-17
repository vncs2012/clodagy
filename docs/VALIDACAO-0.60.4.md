# Clodagy 0.60.4 · Nova conversa com o orquestrador

Em **Equipes**, use **+ Nova conversa** ou o botão **+** da lista lateral. Confira a equipe, a pasta e o perfil. Ao criar a conversa, **Orquestrador** já está selecionado. Escreva o pedido sem precisar usar uma menção. Para voltar de um subagente, clique em **Orquestrador** na lateral.

![Nova conversa com o orquestrador selecionado na lateral e no campo de mensagem](chat/orquestrador-0.60.4/nova-conversa.png)

## Fluxo completo de uma skill local

O perfil da skill vem selecionado na criação. Se escolher outro perfil, a sala usa o modelo e o esforço padrão dele. A equipe salva na biblioteca continua com a configuração original.

1. Clique em **Revisar pedido**. Confira a tarefa, o perfil, a pasta e a instrução antes de autorizar o primeiro envio. A [revisão inicial](chat/orquestrador-0.60.4/revisao-1.png) mostra o número da própria conversa quando ela está vazia e disponível.
2. Para continuar, escreva na mesma sala. Em **Revisar resposta**, confira a opção [Continuar na conversa](chat/orquestrador-0.60.4/revisao-2.png). Manter a opção marcada retoma a mesma tarefa e a sessão compatível.
3. **Abrir orquestrador** mostra [a tarefa com os pedidos e as respostas](chat/orquestrador-0.60.4/tarefa.png). Cada pedido ainda tem uma rodada para acompanhar o progresso da skill. Use **+ Nova conversa** para [separar dois assuntos](chat/orquestrador-0.60.4/duas-conversas.png).

O uso da própria tarefa também vale para salas locais vazias criadas antes desta versão. Se uma sala já iniciou o trabalho em outra tarefa, a retomada mantém a conversa compatível existente. Os históricos antigos permanecem separados. Veja os [critérios de continuidade](VALIDACAO-0.60.2.md).

Cartões, SSH, pastas isoladas, revisões independentes e etapas com parecer, liberação ou receita usam execuções separadas. Em equipes de papéis, o orquestrador responde ou propõe um plano. As menções a papéis e a `@todos` continuam disponíveis.

## Validação em 15 de dezembro de 2026

Os testes gráficos usaram projetos descartáveis, Xvfb e CLIs simuladas. Os testes conferiram o conteúdo enviado, a tarefa e a identidade da sessão. Nenhuma conta real de provedor foi usada.

- Com Claude Code e Codex, criei uma sala pelo cabeçalho de um fluxo. Trocar de `@todos` para o orquestrador pela lateral preservou o texto. O primeiro envio aguardou a revisão e usou a tarefa da sala. Após reiniciar, o segundo pedido com `@orquestrador` retomou a sessão. Com Codex, o botão **+** criou outra sala com uma sessão independente.
- Em uma [sala de teste vazia de número 49](chat/orquestrador-0.60.4/sala-49.png), a [confirmação](chat/orquestrador-0.60.4/revisao-49.png) apontou a própria tarefa 49. Dois pedidos com uma reinicialização entre eles mantiveram o identificador da sessão, modelo, esforço e rascunho de Tarefas. O próximo número disponível continuou sendo 50.
- Nas salas antigas que já tinham uma tarefa vinculada, os testes verificaram a retomada, a escolha de trechos de histórico, a preservação dos rascunhos e a opção de iniciar outra sessão.

Passaram os 568 testes Rust e os [67 cenários gráficos de integração](chat/orquestrador-0.60.4/cenarios.json). O Clippy passou em desenvolvimento e produção. A formatação e o Ruff também passaram. O executável usa glibc 2.35 e tem SHA-256 `3018a74e784a8edf01789181130c9a49b1051cbaa76aa7ea03236720bafa4be8`.

Para reproduzir os testes de criação, siga os [pré-requisitos da suíte de Equipes](../README.md#validar-a-integração-de-equipes) e rode os comandos na raiz do projeto.

```sh
python3 -B scripts/validate_team_continuation.py --orchestrator --claude --out /tmp/clodagy-orquestrador-claude
python3 -B scripts/validate_team_continuation.py --orchestrator --out /tmp/clodagy-orquestrador-codex
```
