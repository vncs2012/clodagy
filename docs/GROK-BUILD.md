# Grok Build no Clodagy

Esta integração pertence à árvore de desenvolvimento. Confira o changelog antes de procurar o recurso em um pacote já publicado.

## Primeira conversa

1. Instale a [CLI oficial](https://github.com/xai-org/grok-build) e execute `grok --version`, `grok agent --help` e `grok login` no seu shell. A autenticação pertence à CLI.
2. No Clodagy, abra **Painel → Diagnóstico → Verificar novamente**. A descoberta procura `grok` no PATH e em `~/.grok/bin`. Se o executável aparecer apenas no terminal, confira se a ajuda principal identifica Grok Build e a de `agent` lista `stdio`. Um cadastro manual não passa por sondagem automática.
3. Escolha uma pasta de teste, **Nova tarefa → Grok Build → Iniciar conversa**. Peça uma explicação do README. Antes de permitir uma operação, confira o pedido. O uso autenticado pode consumir franquia.
4. Feche e reabra o Clodagy. Ao enviar a próxima instrução, o aplicativo tenta carregar a sessão se a CLI anunciar `loadSession`. Em caso de erro de autenticação, use `grok login` e retome a tarefa.

## Como o adaptador funciona

O terminal abre o executável interativo. No chat, o transporte passa `agent` e `stdio` como argumentos separados. A negociação exige ACP v1 com capacidades anunciadas. O cliente aguarda a criação ou carga da sessão antes de enviar a instrução. O cancelamento usa `session/cancel`. O aplicativo não acrescenta aprovação automática. Modelos dependem das opções da sessão. Agendamentos e coordenação automática de salas ficam fora desta integração.

## Validação reproduzível

Em Linux, com as dependências do [workflow](../.github/workflows/linux.yml), execute na raiz:

```sh
cargo test --locked -- --test-threads=1
cargo build --locked
for cli in grok opencode; do
  LIBGL_ALWAYS_SOFTWARE=1 xvfb-run -a -s '-screen 0 1500x950x24' \
    /usr/bin/python3 scripts/validate_opencode.py --cli "$cli" \
    --binary target/debug/clodagy --out "target/acp-$cli"
done
```

| Cenário | Evidência esperada |
| --- | --- |
| normal | Modelo confirmado antes da mensagem, recusa e permissão respeitadas, retomada sem duplicação, cancelamento enviado |
| incompativel | Sem envio da tarefa após versão ACP incompatível |
| login | Abertura interrompida sem enviar a tarefa, terminal acessível |
| terminal | Sem tentativa de chat se a ajuda não listar o comando necessário |

Na validação local de 26/12/2026, os quatro cenários passaram nas duas CLIs simuladas. Com o Grok Build real 1.0.116, em diretório temporário sem credenciais, o Clodagy recebeu ACP v1 e a solicitação de autenticação em `session/new` (código -32000). Nenhum prompt foi enviado ao serviço. Respostas autenticadas, consumo e comportamento dos modelos reais permanecem por verificar.
