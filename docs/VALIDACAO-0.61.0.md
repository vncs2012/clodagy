# Clodagy 0.61.0 — Quadro e Autonomia

O Quadro de uma sala de equipe mostra as cinco colunas lado a lado. Arraste o título para mudar a coluna ou abra o menu de três pontos para editar, mover ou excluir. O botão **Compacto** oculta detalhes e etiquetas. Em janelas estreitas, use a barra de rolagem horizontal.

## Testar sem iniciar uma CLI

1. Abra **Equipes** com **Ctrl+Alt+E**, escolha uma sala e clique em **Quadro**. Se estiver em uma execução de projeto, escolha **Abrir quadro** ou **Criar sala com quadro**.
2. Crie um cartão em **+ Novo cartão**. Defina um título e um responsável. Confirme que aparece em **A fazer**.
3. Arraste o título para **Em andamento**. Isso só muda a coluna. A indicação **Em execução** identifica o cartão realmente ativo. A entrada manual em **Para revisar** fica bloqueada.
4. Volte para **A fazer**. Busque pelo número local com `#`, pelo título, pelos detalhes ou por uma etiqueta. Experimente filtrar por responsável.
5. Clique em **Preparar rodada**. Confira a pasta, o objetivo e o executor na aba **Conversa**. Use **Descartar plano** para voltar sem enviar o pedido.

## Executar com a equipe certa

- **seu-bugnaldo · Fluxo completo** usa um orquestrador por cartão. Em **Detalhes**, informe o que fazer e inclua a URL completa da tarefa do GitLab, inclusive se a issue foi importada. O objetivo da rodada é formado pelo título e pelos detalhes. A sessão da skill recebe esse objetivo após **Iniciar rodada** ou **Confiar e iniciar rodada**. Acompanhe **Fluxo**, **Atividade** e a conversa do orquestrador. Os botões de lote ficam desabilitados nesse tipo de sala.
- **Autonomia** distribui os cartões entre papéis independentes disponíveis. Confira as sugestões, a quantidade e o teto de tokens. Clique em **Iniciar lote** para autorizar a fila. Cada cartão abre uma conversa nova na pasta da sala. O lote roda um cartão por vez. Para cancelar os seguintes, use **Parar após este cartão**.
- **Lote com validação** usa uma equipe com implementação, etapas dependentes, parecer e receita. Cada cartão usa uma worktree própria. Após a validação, confira **Ver evidências** e **Revisar integração** antes de integrar localmente.

Os dois lotes respeitam os filtros ao abrir a prévia. Só entram cartões aptos em **A fazer**. Mudar o filtro depois de iniciar não altera a fila autorizada. Ao fechar o aplicativo, a autorização do lote termina.

Uma rodada comum pode terminar em **Concluído** ou **Bloqueado**. Confira a resposta e o diff antes de aceitar o trabalho. Mudar a coluna pelo quadro não altera a issue no GitLab.

## Fazer um primeiro teste com seu-bugnaldo

Comece com um cartão chamado **Analisar a tarefa do cadastro**. Substitua o campo entre colchetes pela URL real e use este texto em **Detalhes**.

> Analise a tarefa [URL completa do GitLab]. Resuma o problema, os critérios de aceite e as dúvidas. Não altere o código nem publique nada no GitLab.

Clique em **Preparar rodada** e confira se a URL aparece no objetivo. A primeira confirmação envia um pedido de análise. Se quiser implementar depois, crie outro cartão com o link e um pedido explícito de correção como este.

> Corrija a tarefa [URL completa do GitLab]. Siga o fluxo de implementação do seu-bugnaldo, confira os critérios de aceite e apresente as evidências dos testes e do QA. Pare na entrega local. Não publique nada no GitLab.

O cartão tem uma sessão própria. Inclua nele os dados necessários para começar. Para esclarecer uma dúvida da rodada anterior, abra a conversa do cartão anterior. Confira o que foi efetivamente testado e se ficaram pendências. Uma análise também pode terminar em **Concluído** sem produzir uma mudança de código.

## Verificações locais

O teste gráfico com CLI simulada verificou o arraste, a proteção de **Para revisar**, a filtragem de um único cartão, o descarte da prévia, a execução sequencial e a reabertura. O teste de fluxo completo usou um repositório temporário e verificou a integração de um cartão e a proteção do segundo após a mudança da base.
