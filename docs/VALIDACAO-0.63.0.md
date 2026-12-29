# Clodagy 0.63.0 — Modelos no Quadro e nos cartões

## Fazer um primeiro teste com seu-bugnaldo

1. Abra **Equipes** com **Ctrl+Alt+E**, escolha a sala existente de **seu-bugnaldo · Fluxo completo** e abra **Quadro**.
2. Clique no botão ao lado de **Orquestrador**. Confira o **Perfil local** e clique em **Consultar CLI**. Se o Claude pedir **Confiar e consultar**, confira a pasta antes de aceitar. Essa consulta busca a lista de modelos. Ela não envia o cartão para execução.
3. Escolha o modelo e, se a CLI informar os níveis disponíveis, o esforço de raciocínio. Clique em **Salvar no quadro**. A escolha fica só nessa sala. Salas existentes mantêm o modelo original até você fazer uma alteração.
4. Para usar outro modelo em um pedido, clique em **Modelo** no cartão ou em **••• → Modelo do cartão…**. Escolha o modelo e o esforço e clique em **Salvar no cartão**. O botão passa a indicar **Próprio**. Passe o mouse sobre ele para ver a seleção completa.
5. Com **Arraste automático**, arraste o título de **A fazer** para **Em andamento**. Se aparecer **Confiar e iniciar**, confira o pedido, o perfil e a pasta. Essa autorização de execução é separada da consulta de modelos e vale para a sala até fechar o aplicativo. A execução pode consumir cota.
6. Acompanhe **Atividade** e **Abrir orquestrador**. Se a CLI solicitar acesso ou a tarefa precisar de uma decisão, responda na conversa. Em **Para revisar**, confira o relatório ou as evidências e decida se aprova a entrega. O quadro não publica automaticamente no GitLab.

Para testar só o diagnóstico, crie um cartão manual com o seguinte pedido.

> Leia a documentação local e descreva como rodar os testes do projeto. Entregue somente um relatório, sem alterar arquivos nem publicar nada.

## Qual modelo será usado

| Escolha | Efeito |
|---|---|
| **Salvar no quadro** | Altera o padrão das próximas execuções do quadro. A Biblioteca e as conversas existentes permanecem iguais. |
| **Salvar no cartão** | Mantém uma escolha própria para esse cartão quando você altera o modelo do quadro. |
| **Fixar neste cartão** | Grava o valor herdado como escolha própria depois de salvar. |
| **Usar padrão do quadro** | Remove a escolha própria depois de salvar. O cartão volta a acompanhar o quadro. |
| **Usar padrão da equipe** | Volta ao valor original da equipe dessa sala depois de salvar no quadro. |
| **Padrão do perfil** | Deixa o perfil local escolher seu modelo. Para voltar a herdar o quadro, use **Usar padrão do quadro**. |

Aguarde o fim da execução ou do lote para trocar o modelo. Para editar um cartão em revisão ou concluído, reabra-o em **A fazer**. Mover um cartão de **Bloqueado** para **Em andamento** no modo automático inicia outra tentativa. O modo com confirmação mostra uma prévia a cada arraste. No modo manual, use **Preparar rodada**.

## Sessões e papéis

Cada cartão iniciado pelo arraste abre uma sessão nova do orquestrador com a mesma skill e o pedido do cartão. A escolha do modelo não altera as configurações dos subagentes internos da skill. Para continuar uma conversa anterior, abra a execução correspondente no histórico.

Em um repositório Git, o quadro prepara uma worktree por cartão a partir do último commit. Se houver uma reprovação corrigível, a automação pode abrir uma nova sessão de correção com o modelo escolhido, a mesma worktree e o motivo da reprovação. Sem Git, o trabalho ocorre diretamente na pasta da sala e pode alterar arquivos antes da revisão.

Nas equipes por papéis, abra **Modelos** e escolha um papel para configurar o modelo e o esforço no perfil desse papel. Cada papel pode ter uma exceção no cartão. Testes e QA acrescentados automaticamente pelo quadro usam o perfil e o modelo do executor.

## Verificação reproduzível

A suíte Rust inclui testes de persistência, herança, restauração, bloqueio durante a execução e seleção por papel. No Linux com Xvfb, xdotool, Pillow e Git, rode a partir do código-fonte para verificar os seletores com dois modelos simulados, a reabertura da sala e as duas execuções em pastas temporárias.

```sh
python3 scripts/validate_team_column.py --binary "$(command -v clodagy)" --scenario models
```
