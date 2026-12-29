# Clodagy 0.64.2 — Verificação de origem em quadros compartilhados

## Fazer um primeiro teste com seu-bugnaldo

1. Abra a sala de código em **Equipes → Quadro**. Os cartões e preferências da versão anterior continuam disponíveis.
2. Confira se a etiqueta de projeto no cartão corresponde ao perfil local do Seu-Bugnaldo. Se ela mudou no GitLab depois da importação, confira os dados antes de repetir a tarefa.
3. Com **Arraste automático**, mova o cartão de **Bloqueado** ou **A fazer** para **Em andamento**. A atualização não executa cartões por conta própria.
4. A fila confere a origem antes de criar a worktree. Quando houver vaga, acompanhe a sessão em **Abrir conversa**. Em **Confirmar arraste**, confira a prévia antes de iniciar. No modo manual, o arraste apenas muda a coluna.

## Como o Clodagy escolhe o projeto

Issues do próprio repositório continuam sendo verificadas pelos remotos Git. Para um quadro GitLab compartilhado, o programa lê os perfis em `projetos` do arquivo local do Seu-Bugnaldo, respeitando `GRT_CONFIG` ou a pasta de configuração do usuário. Por padrão o arquivo fica em `~/.config/seu-bugnaldo/local.json`.

O host e o caminho da issue devem corresponder a `gitlab_host` e `board`. O Clodagy usa a etiqueta importada que corresponde a `etiqueta_projeto` e exige que o endereço de busca do remoto `origin` corresponda a `repositorio` no mesmo servidor. Uma etiqueta de projeto ausente, desconhecida ou ambígua bloqueia o início. O título e o texto da tarefa não escolhem o projeto. A verificação é local e não altera remotos, arquivos de configuração ou issues.

Ao verificar um endereço de busca HTTPS local, a versão 0.64.2 compara o servidor, a porta e o caminho do repositório. A parte reservada a usuário e senha não participa da comparação e não aparece no diagnóstico. A verificação mantém o remoto original. Links de issues com credenciais continuam sendo rejeitados.

O modo **Inteligente** mantém até três execuções por sala. A fila pula tarefas impedidas por área ou dependência e libera a próxima apta. Fechar o aplicativo cancela os pedidos em espera. Sem Git, a fila trabalha sequencialmente. Para issues importadas, a origem precisa de um remoto Git verificável.

## Testes reproduzíveis

O teste Rust `https_fetch_identity_ignores_userinfo_but_requires_the_expected_project` cobre remotos HTTPS autenticados e rejeita diferenças de host, porta e projeto. Os cenários gráficos usam repositórios descartáveis e agentes simulados. O primeiro repete o arraste de um cartão bloqueado com quadro e repositório distintos. O segundo verifica que um remoto secundário correto não autoriza a execução em outro projeto. O terceiro usa um remoto HTTPS com identificação fictícia.

```sh
python3 scripts/validate_team_column.py --binary "$(command -v clodagy)" --scenario shared
python3 scripts/validate_team_column.py --binary "$(command -v clodagy)" --scenario foreign
python3 scripts/validate_team_column.py --binary "$(command -v clodagy)" --scenario https
```
