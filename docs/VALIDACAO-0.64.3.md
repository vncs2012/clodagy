# Clodagy 0.64.3 — Checkpoints em projetos grandes

## Como repetir um cartão bloqueado

Abra a mesma sala em **Equipe → Quadro**. Com **Arraste automático**, mova o cartão de **Bloqueado** para **Em andamento**. A fila prepara uma nova pasta de trabalho e cria o checkpoint antes de chamar o agente. Aguarde a conferência dos arquivos. A atualização por si só não inicia uma execução.

## O que o checkpoint preserva

O Clodagy confere os arquivos rastreados em blocos com os objetos locais do índice Git. Quando os bytes coincidem, o checkpoint guarda uma referência ao conteúdo do índice e registra as permissões. Guarda diretamente os bytes diferentes, os destinos dos links e a informação de arquivos ausentes. Não baixa objetos do servidor nem executa filtros de conversão. Os checkpoints antigos continuam legíveis.

A consulta ao índice detalhado aceita até 64 MiB de saída e o registro pode ocupar até 96 MiB. O limite de 64 MiB de conteúdo local se aplica aos bytes que precisam ser copiados. A prévia também limita a 64 MiB por lado os objetos Git a recuperar. Arquivos não rastreados ficam de fora. Mudanças na branch, no commit ou no índice impedem a restauração. Antes de substituir arquivos, o Clodagy confirma a prévia e salva uma cópia de segurança.

## Como verificar

Os testes automatizados cobrem um arquivo rastreado maior que 64 MiB, edições locais, restauração, leitura do formato anterior e alterações concorrentes. Os testes de interface usam uma pasta temporária e um agente simulado.

```sh
cargo test --locked checkpoint
python3 scripts/validate_team_checkpoints.py --binary "$(command -v clodagy)"
python3 scripts/validate_team_column.py --binary "$(command -v clodagy)" --scenario large
```
