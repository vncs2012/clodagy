# Clodagy 0.64.0 — Fila inteligente por sala

## Fazer um primeiro teste com seu-bugnaldo

1. Abra **Equipes** com **Ctrl+Alt+E**, escolha uma sala de **seu-bugnaldo · Fluxo completo** em um repositório Git com pelo menos um commit e abra **Quadro**.
2. Confira **Inteligente · 0/3** no topo. Com a sala e a fila livres, clique nesse botão para escolher o modo e o limite de 1 a 3. O padrão das salas de skill é inteligente com três vagas. A preferência fica salva por sala.
3. Confirme **Arraste automático** ao lado de **Compacto**. O modo **Confirmar arraste** pede autorização para cada cartão. **Arraste manual** só altera a coluna.
4. Crie quatro cartões com títulos diferentes. Para um primeiro teste, peça relatórios separados sobre documentação, testes, dependências e interface. Nos detalhes, indique que deseja apenas análise, sem editar arquivos ou publicar nada.
5. Arraste os títulos de **A fazer** para **Em andamento**. Também é possível iniciar uma nova tentativa a partir de **Bloqueado**. Confira a pasta e aceite **Confiar e iniciar** se o Claude solicitar. Executar várias sessões pode consumir mais cota.
6. Se as três vagas estiverem ocupadas, o quarto cartão aparece na fila. A primeira vaga livre vai para o primeiro cartão apto na ordem de entrada. Um pedido impedido não trava os demais. Abra o contador da fila para ver o motivo da espera ou use **Retirar da fila** para cancelar o pedido antes do preparo.
7. Use **Abrir conversa** no cartão desejado. **Focar execução** seleciona outra sessão da sala para acompanhar em **Fluxo** e **Atividade**. O foco não interrompe as outras sessões.
8. Ao receber uma entrega, consulte **Ver relatório** ou **Ver evidências**. Revise antes de concluir. A vaga é liberada ao chegar a **Para revisar** ou **Bloqueado**, inclusive quando a revisão humana ainda está pendente.

## Dependências e conflitos

Ao criar ou editar um cartão de skill, preencha os campos opcionais abaixo.

- **Depende de** aceita números locais separados por vírgula, como `#1, #3`. O cartão só vai iniciar depois que todos estiverem em **Concluído**. Se algum ficar bloqueado, resolva o bloqueio. Esse campo vale nos três modos de execução por arraste.
- **Áreas** aceita nomes separados por vírgula, como `cadastro, faturamento`. No modo inteligente, tarefas com uma área em comum não rodam ao mesmo tempo. Assim que a outra execução terminar, a próxima poderá começar. Se ela precisar das alterações integradas, use também **Depende de**.

O modo **Inteligente** também compara títulos normalizados, referências a arquivos e links de issues nos pedidos. São indícios de possível sobreposição. Não há como prever todos os arquivos que um agente vai editar. Declare áreas compartilhadas quando houver dúvida. O modo **Paralelo** dispensa essa comparação. **Sequencial** libera uma vaga por vez.

## Modelos e sessões

Clique no perfil ao lado de **Orquestrador**, use **Consultar CLI** e selecione o modelo e o esforço oferecidos pelo perfil. Depois clique em **Salvar no quadro**. A escolha de **Modelo do cartão** tem prioridade. Para desfazer uma exceção, clique em **Usar padrão do quadro** e salve. O quadro confere novamente cartão, modelo, perfil e pasta antes do envio. Cada execução cria uma sessão nova da mesma skill. Os subagentes seguem a configuração própria da skill.

## Isolamento e encerramento

- Em Git, cada cartão recebe uma worktree do último commit. A automação pode realizar uma correção nessa mesma worktree. Não existe integração automática. Se outra entrega avançar a branch de destino, a candidata com base antiga precisa de nova validação antes de integrar.
- Sem Git, o Clodagy executa um cartão por vez diretamente na pasta da sala. Limites globais, cotas e autorizações da CLI continuam valendo.
- Mantenha o Clodagy aberto. A fila pendente existe apenas na sessão atual. Ao fechar, pedidos ainda em espera permanecem na coluna de origem. Execuções ativas interrompidas aparecem em **Bloqueado** ao reabrir. Confira as conversas antes de repetir. O aplicativo não inicia pedidos salvos sem um novo arraste.

## Testes reproduzíveis

Com o código-fonte, Linux, Git, Xvfb, xdotool e Pillow, execute na raiz do projeto. Os cenários usam repositórios temporários e CLIs simuladas.

```sh
python3 scripts/validate_team_column.py --binary "$(command -v clodagy)" --scenario queue
python3 scripts/validate_team_column.py --binary "$(command -v clodagy)" --scenario limit
python3 scripts/validate_team_column.py --binary "$(command -v clodagy)" --scenario models
```

O primeiro cenário mantém três sessões simultâneas, retém uma colisão de área e verifica cinco worktrees e resultados separados. O segundo altera o limite para dois, reabre a sala e verifica a liberação de um cartão dependente após aprovação. O terceiro confere modelos e esforços diferentes para o quadro e o cartão.
