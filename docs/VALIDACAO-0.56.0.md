# Clodagy 0.56.0 · Sincronização Git por etapa

A opção **Sincronizar Git** aparece ao escolher uma máquina SSH na revisão de uma rodada ou execução. O Clodagy apresenta o commit, o tamanho do envio e as alterações de cada arquivo. A etapa usa uma cópia própria no destino. O retorno exige confirmação separada.

[Revisar o envio](chat/sincronizacao/envio.png) · [Encontrar a cópia da sala](chat/sincronizacao/sala.png) · [Conferir o retorno](chat/sincronizacao/retorno.png) · [Ver o aviso de conflito](chat/sincronizacao/conflito.png)

## Verificações de 15 de dezembro de 2026

O teste executou os comandos de preparação, consulta e aplicação com Git real em pastas descartáveis. O SSH e a CLI do agente foram simulados no mesmo computador. Nenhuma credencial ou máquina externa foi usada.

| Cenário | Resultado observado |
|---|---|
| Envio e retorno | A cópia recebeu a edição local e um arquivo novo adicionado ao Git. O arquivo ignorado e o arquivo sem rastreamento ficaram de fora. A pasta de origem remota manteve a edição anterior. |
| Prévia do retorno | Uma segunda edição remota feita após a consulta ficou de fora da aplicação. O projeto recebeu apenas a versão exibida e o índice local permaneceu igual. |
| Continuação | Após reiniciar o aplicativo, a conversa retomou a sessão e a pasta da mesma etapa. |
| Base ausente no destino | A preparação falhou antes de iniciar a CLI. Nenhum pedido foi repetido localmente. |
| Edição local depois da prévia de envio | O Clodagy bloqueou a transferência antes da conexão. |
| Edição local depois da consulta | A aplicação inteira foi bloqueada. A edição foi preservada e o segundo arquivo do patch não foi criado. |
| Sala de equipe | A etapa de implementação usou uma cópia própria sem criar checkpoint local. A consulta pelo menu Máquinas permitiu fechar a prévia sem aplicar. |

Passaram 510 testes Rust, incluindo verificações de exclusões, binários, alterações já commitadas pelo agente, nomes com espaços e apóstrofos, arquivos locais sem rastreamento e limite do patch. O Clippy passou em desenvolvimento e produção. O Ruff verificou o script gráfico. A janela e os atalhos foram validados com as bibliotecas do Ubuntu 22.04.

O SHA-256 do executável Linux x86-64 testado é `90bf66ef303d6cdac53f30a608a4f19599f28e696718e63b16cec26f03a0819e`.

## Uso e limites

O envio parte da raiz do repositório e requer que o commit de base já exista no destino. O limite é de 4 MiB por patch. Para incluir arquivos novos, use `git add` antes de gerar a prévia. As cópias remotas permanecem disponíveis para continuação e usam objetos do repositório de origem. Para enviar uma nova base após a aplicação, inicie outra execução. [Instruções de uso e precauções](../README.md#sincronizar-alterações-git-por-etapa).

## Reprodução

Com o executável em `target/release/clodagy`, Git, Python 3, Pillow, Xvfb e xdotool disponíveis, execute na raiz do projeto.

```sh
cargo test --locked machine::sync
for case in standard stale missing conflict room
do
    python3 scripts/validate_team_sync.py --scenario "$case" --out "/tmp/clodagy-056-$case"
done
```
