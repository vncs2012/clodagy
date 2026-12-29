# Clodagy 0.62.0 — Automação por coluna

## Fazer um primeiro teste com seu-bugnaldo

1. Abra **Equipes** com **Ctrl+Alt+E**, escolha **seu-bugnaldo · Fluxo completo** e abra a sala do projeto certo. Entre em **Quadro**.
2. Confira o seletor **Arraste automático** ao lado de **Compacto**. Cada sala guarda sua escolha. Cartões antigos parados em **Em andamento** ficam onde estão. Para iniciar um deles, volte primeiro para **A fazer**.
3. Use **Importar issues**. A URL de origem entra no pedido automaticamente. A importação e a criação de um cartão apenas o colocam em **A fazer**. Para informar outra tarefa manualmente, use **+ Novo cartão** e cole a URL completa em **Detalhes**.
4. Para experimentar só uma análise, use o exemplo abaixo em um cartão manual e substitua o texto entre colchetes.
5. Arraste o **título** para **Em andamento**. O menu **••• → Em andamento** faz o mesmo. Se o Claude Code pedir confiança, confira a pasta, os papéis e o pedido antes de clicar em **Confiar e iniciar**. A autorização cobre essa sala e as worktrees criadas pelo quadro até fechar o aplicativo. Cancelar mantém o cartão na origem.
6. Observe **Preparando…** e **Em execução**. Acompanhe **Fluxo**, **Atividade** e **Abrir orquestrador**. Confira também as solicitações de permissão da CLI. Para interromper, use **Atividade**.
7. Em **Para revisar**, abra **Ver relatório** e, se a análise estiver correta, clique em **Aprovar e concluir**.

> Analise a tarefa [URL completa do GitLab]. Apresente os critérios de aceite, os pontos de dúvida e a proposta de solução. Somente diagnóstico, sem editar arquivos ou publicar no GitLab.

## Implementar uma correção

> Implemente a correção da tarefa [URL completa do GitLab]. Valide os critérios de aceite com testes e QA. Entregue o commit local na worktree do cartão, sem publicar no GitLab.

- Cada movimento inicia um único cartão em uma sala livre. O próximo exige outro movimento. Um novo arraste de **Bloqueado** inicia uma nova tentativa. Acrescente a resposta à dúvida nos detalhes antes de repetir. A tentativa anterior pode ser consultada no histórico.
- Com Git, a equipe recebe uma worktree criada a partir do último commit. Edições ainda sem commit na pasta principal ficam de fora. A origem de uma issue importada precisa corresponder a um remoto do projeto. O Clodagy preserva as worktrees para inspeção.
- O orquestrador da skill segue o SKILL.md local. O Clodagy exige evidências identificadas de testes e QA e compara o SHA informado com o candidato entregue. O conteúdo dos pareceres vem do agente. Confira os comandos e as provas no histórico.
- Em equipes por papéis, o quadro usa o responsável e os pré-requisitos, inclui verificações dependentes e complementa testes ou QA ausentes com conversas separadas no perfil do executor. Sem responsável, prefere um papel de desenvolvimento e, na ausência dele, usa o primeiro papel. Liberações configuradas, cotas e limites continuam valendo.
- Se houver reprovação por defeito corrigível, o Clodagy tenta uma correção na mesma pasta, dentro dos limites da equipe, e repete as verificações. Nova reprovação, dúvida, interrupção, falha de execução ou evidência insuficiente levam a **Bloqueado**. Abra **Ver bloqueio** e a conversa vinculada. Permissões pendentes podem manter a rodada em espera.
- Em **Para revisar**, abra **Ver evidências** e **Revisar integração**. Confira a branch, os commits e as alterações. Marque a autorização e use **Integrar localmente**. Só uma integração bem-sucedida conclui essa entrega. Se o destino avançou ou o candidato mudou, refaça a validação sobre a base correta. O quadro não publica no GitLab.
- **Sem Git**, a execução usa diretamente a pasta da sala. Alterações podem ser feitas antes da sua revisão. Não há isolamento nem integração Git. O resultado é um relatório, e pareceres sem versão Git podem exigir decisão manual em **Fluxo**.

## Escolher o comportamento do arraste

| Modo | Ao mover para Em andamento |
|---|---|
| Automático, padrão | Inicia o trabalho após as autorizações necessárias. Pode consumir cota. |
| Semiautomático | Mostra o pedido, papéis e pasta. Aguarda sua confirmação em cada cartão. |
| Manual | Muda somente a coluna. |

**Preparar rodada** continua disponível para o fluxo manual anterior. Os botões de lote seguem as regras próprias de cada equipe. Fechar e reabrir o Clodagy nunca autoriza outra execução por coluna.

## Como reproduzir os testes

A suíte Rust cobre migração de quadros, proteção do cartão, leitura de pareceres, roteamento, dependências e criação de etapas. Para o teste gráfico em Linux com Xvfb, xdotool, Pillow e Git, execute o comando abaixo na raiz do código. O teste usa um perfil descartável, uma CLI simulada e um repositório Git temporário.

```sh
python3 scripts/validate_team_column.py --binary "$(command -v clodagy)" --scenario retry
```

Os cenários adicionais são `team`, `block`, `reject`, `confirm`, `report` e `stale`. Eles cobrem equipe com papéis, dúvida, segunda reprovação, confirmação, entrega sem código e divergência do commit.
