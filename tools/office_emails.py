#!/usr/bin/env python3
"""Electronic mail on the 1970s office's green terminals.

The office is a "parallel" late 1970s in which everyone has a terminal and
electronic mail is how the company talks. Each Terminal_70s (its screen is a
GUI screen, material ``terminal_screen``, see engine.gui_models) shows a
green-phosphor GUI drawn in Fio's ``terminal`` style: the mail program's
title bar, an 80-column page and its command line.

What a terminal shows (:func:`terminal_screen`, by its index):

* **the corporate memo** -- one message from Administration to all staff,
  the same on every terminal that shows it;
* **a personal message** -- unique to the terminal: written from scenes
  (lunch, a leaving collection, the clocks going back, a lost stapler ...)
  with their own people, places, times and turns of phrase, so no two
  terminals show the same message;
* **junk mail** -- the circulars, chain letters and offers everyone gets
  (a few, shared, as junk is);
* now and then a mailbox listing (unique: its owner's own mail), a reply
  half typed, or the sign-on screen.

Mail is dated the week of 23 October 1978 (Thursday the 26th is "today"),
in the header form of the day (``Date: 26 Oct 1978 0914-BST``, ``PRYCE at
ACCTS``). The company and everyone in it are invented.

    terminal_props(i)  ->  {'gui_faces': {'terminal_screen': layout}}

for a Prop of ``1970s/Terminal_70s.obj``: ``things.model(name, path, x, z,
**terminal_props(i))``. Indices are any integers; the same index always
gives the same screen.

    python3 tools/office_emails.py [N]     # print the first N screens
"""

from __future__ import annotations

import hashlib
import os
import random
import sys
import textwrap

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, os.path.dirname(HERE))

#: The model material that is the terminal's screen.
SCREEN_MATERIAL = 'terminal_screen'
COLUMNS, ROWS = 80, 24
#: The canvas: 8 by 20 GUI pixels a character (VT323's proportions), so 80
#: columns by 24 rows fill 640 by 480, the screen's 4:3.
CHAR_W, CHAR_H = 8, 20
CANVAS = (COLUMNS * CHAR_W, ROWS * CHAR_H)
#: Text is kept off the tube's rounded corners: this many columns either side.
MARGIN = 2
WIDTH = COLUMNS - 2 * MARGIN
#: The body's rows (between the headers and the command line).
BODY_ROWS = 13

COMPANY = 'HALVERSON-CREE'
SYSTEM = 'HCMAIL'
TODAY = (26, 'Thu')

# --- people and places -----------------------------------------------------------

FIRST = ('Alan', 'Brenda', 'Colin', 'Dorothy', 'Derek', 'Elaine', 'Frank', 'Gillian', 'Gordon', 'Hazel',
         'Ian', 'Janet', 'Keith', 'Linda', 'Malcolm', 'Margaret', 'Neil', 'Pauline', 'Roger', 'Sandra',
         'Trevor', 'Valerie', 'Barry', 'Carol', 'Dennis', 'Eileen', 'Graham', 'Irene', 'Kenneth', 'Lorraine',
         'Martin', 'Norma', 'Philip', 'Rita', 'Stuart', 'Wendy', 'Anil', 'Priya', 'Winston', 'Joyce',
         'Desmond', 'Yvonne', 'Clive', 'Maureen', 'Raymond', 'Shirley', 'Tony', 'Beverley', 'Geoffrey',
         'Marion', 'Terence', 'Angela', 'Mohammed', 'Sunita', 'Delroy', 'Bernadette', 'Hugh', 'Patricia')
SURNAMES = ('PRYCE', 'OKAFOR', 'HALLORAN', 'BRISCOE', 'DUNMORE', 'FENWICK', 'GALLAGHER', 'HOLLIS',
            'IRVING', 'JAMIESON', 'KERSHAW', 'LOMAX', 'MACREADY', 'NUTTALL', 'OSBORNE', 'PATEL',
            'QUINLAN', 'RADCLIFFE', 'SHAH', 'THORNTON', 'UPTON', 'VARLEY', 'WHITTAKER', 'YATES',
            'ASHWORTH', 'BAXENDALE', 'CROWTHER', 'DOBBS', 'ELLWOOD', 'FAIRCLOUGH', 'GREENHALGH', 'HEPWORTH',
            'INGHAM', 'KHAN', 'LEDGER', 'MOSS', 'NAYLOR', 'OLDROYD', 'PICKUP', 'RAMSBOTTOM', 'SUTCLIFFE',
            'TATTERSALL', 'WALMSLEY', 'ADEBAYO', 'BRENNAN', 'CHANDRA', 'DOYLE', 'EZEKIEL', 'FOSTER',
            'GRANT', 'HUSSAIN', 'JOSEPH', 'KAUR', 'MENSAH', 'NOLAN', "O'NEILL", 'ROWLANDS', 'SINGH')
HOSTS = ('ACCTS', 'PAYROLL', 'PERSONNEL', 'ADMIN', 'SALES', 'PURCHASING', 'RECORDS', 'TRAFFIC', 'LEGAL',
         'STORES', 'PLANNING', 'TYPING', 'SYSTEMS', 'AUDIT', 'TRANSPORT', 'DESPATCH', 'ESTATES', 'CREDIT')
PUBS = ('the Feathers', 'the Crown', 'the Wheatsheaf', 'the Railway', 'the Bell', 'the Plough',
        'the Woolpack', 'the Grapes', 'the Red Lion', 'the Fleece', 'the Swan', 'the Globe')
DISHES = ('shepherd\'s pie', 'the curry', 'fish on Friday', 'the gammon', 'liver and onions',
          'the quiche', 'toad in the hole', 'the chicken Kiev', 'Black Forest gateau', 'spotted dick')
WEEKDAYS = (('Mon', 23), ('Tue', 24), ('Wed', 25), ('Thu', 26))


class Person:
    def __init__(self, first, surname, host):
        self.first, self.surname, self.host = first, surname, host

    @property
    def user(self):
        return '%s.%s' % (self.first[0].upper(), self.surname)

    @property
    def address(self):
        return '%s at %s' % (self.user, self.host)


def _rng(*key):
    digest = hashlib.sha256(repr(key).encode('utf-8')).digest()
    return random.Random(int.from_bytes(digest[:8], 'big'))


def person(rng, avoid=()):
    while True:
        p = Person(rng.choice(FIRST), rng.choice(SURNAMES), rng.choice(HOSTS))
        if all(p.surname != q.surname for q in avoid):
            return p


def _time(rng, lo=8, hi=17):
    return '%02d%02d' % (rng.randint(lo, hi), rng.choice((2, 5, 9, 11, 14, 17, 21, 26, 30, 33, 38, 41,
                                                           44, 47, 52, 55, 58)))


def _date(rng, latest=None):
    days = [d for d in WEEKDAYS if latest is None or d[1] <= latest]
    day = rng.choice(days)
    return day, '%d Oct 1978 %s-BST' % (day[1], _time(rng))


# --- what the messages say -----------------------------------------------------------

CORPORATE = {
    'from': 'R.W.ASHCROFT at ADMIN',
    'to': 'ALL-STAFF',
    'cc': 'DEPT-HEADS',
    'subject': 'USE OF THE ELECTRONIC MAIL SERVICE',
    'date': '23 Oct 1978 0830-BST',
    'body': (
        'With effect from Monday 30 October all internal memoranda of one page '
        'or less are to be sent by electronic mail and not by the internal post.\n'
        'Staff are reminded that:\n'
        ' 1. Terminals are provided for company business. Personal messages '
        'occupy space on the central system and may be deleted without notice.\n'
        ' 2. Messages are kept for 30 days. Anything to be kept longer must be '
        'printed (H) and filed in the usual way.\n'
        ' 3. Sign off (LOGOUT) before leaving a terminal. Passwords are not to '
        'be written on or near the terminal.\n'
        ' 4. No smoking at terminal desks. Ashtrays are at the end of each row.\n'
        ' 5. Access to Levels 3 and 4 remains restricted. Do not ask.\n'
        'R.W. Ashcroft, Director of Administrative Services'),
}

#: Junk mail: shared, as junk is. (sender, subject, body)
JUNK = (
    ('PROMO at MERCHNET', 'LOWEST PRICES ON CARBON PAPER -- THIS WEEK ONLY',
     'ATTENTION ALL OFFICE MANAGERS!!\nTYPEWRITER RIBBONS, CARBON PAPER, STENCILS AND CORRECTION FLUID AT '
     'PRICES YOU WILL NOT BELIEVE. 20% OFF ORDERS OVER 25 POUNDS. FREE BIRO WITH EVERY ORDER.\n'
     'REPLY "YES" TO THIS MESSAGE AND A REPRESENTATIVE WILL CALL.\nTHIS OFFER IS NOT REPEATABLE.'),
    ('CHAINLETTER at UNKNOWN', 'DO NOT BREAK THE CHAIN',
     'This message has been around the world nine times. Send a copy to TEN people within 24 hours and '
     'good fortune will come to you.\nA clerk in Stockport sent it on and was promoted within the week. '
     'A supervisor in Derby deleted it and lost his parking space.\nDo not keep this message. '
     'It must leave your terminal within 24 hours.'),
    ('HOLIDAYS at SUNSEEKER', 'YOU HAVE BEEN SELECTED -- 14 NIGHTS ON THE COSTA',
     'CONGRATULATIONS! YOUR TERMINAL NUMBER HAS BEEN SELECTED FOR A FORTNIGHT IN THE SUN FOR TWO.\n'
     'FLIGHTS FROM GATWICK OR MANCHESTER. HALF BOARD. PRIVATE BALCONY.\n'
     'TO CLAIM, SIMPLY ATTEND A SHORT PRESENTATION ON APARTMENT OWNERSHIP AT A HOTEL NEAR YOU.\n'
     'NO OBLIGATION.'),
    ('SOCIAL at CLUBHOUSE', 'GRAND DINNER DANCE -- TICKETS NOW ON SALE',
     'The Sports and Social Club Grand Dinner Dance, Saturday 9 December.\n'
     'Prawn cocktail, roast beef, sherry trifle. Dancing to the Ray Kingsley Sound until late.\n'
     'Tickets 4.50 each from Social Club representatives. Carriages at 1 a.m.\nDress: lounge suits.'),
    ('OPPORTUNITY at FINLINK', 'MAKE MONEY FROM YOUR TERMINAL',
     'ARE YOU EARNING WHAT YOU ARE WORTH?\nHUNDREDS OF OFFICE WORKERS ARE EARNING AN EXTRA 40 POUNDS A '
     'WEEK IN THEIR SPARE TIME. NO SELLING. NO EXPERIENCE NEEDED.\nSEND A STAMPED ADDRESSED ENVELOPE AND '
     '2 POUNDS FOR FULL DETAILS. YOU CANNOT LOSE.'),
    ('DIGEST at SYSTEMS', 'SYSTEMS OFFICE WEEKLY DIGEST NO. 41',
     'This week: why your terminal beeps; the line printer on 2 is NOT a coffee warmer; the central '
     'system will be down from 1800 Saturday for maintenance.\nAnyone with a box of 80-column cards in '
     'their desk drawer: we want them back. No questions asked.\nRemember: the Systems Office cannot '
     'recover a message you deleted yourself.'),
    ('SALES at DICTAPHONICS', 'THE DESK THAT LISTENS',
     'Why type it when you can say it?\nOur new desk dictation unit fits in a drawer and records a full '
     'working day on one cassette. Your typing pool will thank you.\n'
     'Demonstrations in your office at no charge. Reply DEMO.'),
    ('NOTICE at ESTATES', 'CAR PARK B -- RESURFACING',
     'Car Park B will be closed from Monday 30 October for resurfacing. Staff with B permits may use '
     'Car Park D (the far one).\nA courtesy minibus will NOT be provided.\nVehicles left in Car Park B '
     'after 1900 Friday will be removed.'),
)

#: Personal messages: scenes, each a subject and a body, written with the
#: names and details of :func:`personal`. ``{to}`` and ``{me}`` are first
#: names; the rest are filled from the lists above.
SCENES = (
    ('lunch', ('Lunch?', 'Lunch today?', 'Dinner hour'), (
        '{to},\nAre you going over to {pub} at one? {other} says {dish} is on. I will save you a seat if '
        'you are not stuck with the {dept} figures again.\n{me}',
        'Canteen or {pub}? I cannot face {dish} two days running. Meet by the lifts at {clock}.\n{me}')),
    ('collection', ('Collection for {other}', 'Leaving do -- {other}', '{other}\'s card'), (
        '{to},\nWe are having a whip-round for {other}, who is leaving on Friday after {years} years in '
        '{dept}. The card and the envelope are in my top drawer. 50p or whatever you can manage.\n'
        'Drinks at {pub} after work Friday. Please do not tell {other}.\n{me}',
        'Have you signed {other}\'s card yet? It is going round {dept} this afternoon and then it comes '
        'back to me. We have {pounds} so far -- enough for the carriage clock, I think.\n{me}')),
    ('clocks', ('Clocks go back Sunday', 'Sunday', 'Extra hour'), (
        '{to} -- just a reminder the clocks go back on Sunday, so do not turn up an hour early on Monday '
        'like last year. {other} still has not lived it down.\n{me}',
        'An extra hour in bed on Sunday and I will be spending it on the {dept} returns. Do you want '
        'anything from the cash and carry?\n{me}')),
    ('stapler', ('My stapler', 'Has anyone seen my stapler', 'Stapler (again)'), (
        '{to},\nWhoever has borrowed the heavy stapler from my desk, could they please put it back. '
        'It has my name on it in red DYMO tape. It is not hard to spot.\nThank you.\n{me}',
        'Found your stapler in the copier room under a ream of A4. Somebody had been using it to wedge '
        'the lid. I have put it in your in-tray.\n{me}')),
    ('testing', ('test', 'Testing', 'Is this working?'), (
        'Testing. {to}, can you see this? {other} showed me how to do it but I am not sure it has gone. '
        'If you get it please ring me on {ext}.\n{me}',
        'THIS IS A TEST. SORRY ABOUT THE CAPITALS I CANNOT FIND HOW TO TURN THEM OFF.\n{me}')),
    ('baby', ('Good news!', '{other}\'s baby', 'It\'s a girl'), (
        '{to},\n{other} rang from the hospital -- a little girl, 7lb 2oz, both doing well. They are '
        'calling her {baby}. There is a card going round {dept} if you want to sign it.\n{me}',
        'Did you hear? {other} had the baby last night, a boy, {baby}. We are getting flowers from the '
        'whole floor. Put something in the tin on my desk.\n{me}')),
    ('copier', ('Copier on {floor}', 'The copier', 'Copier jammed AGAIN'), (
        'The copier on {floor} is jammed again and the little door is stuck. I have put a note on it. '
        'If anyone needs 40 copies of the {dept} return by eleven, it will have to go to the typing pool.\n'
        '{me}',
        '{to},\nDo not use the copier on {floor}. It is eating paper and it smells of hot dust. The '
        'engineer is coming Monday, they say.\n{me}')),
    ('football', ('Five-a-side', 'Thursday football', 'Team for Saturday'), (
        '{to},\nWe are one short for five-a-side on Thursday night. {other} has done his knee again. '
        'Can you play? 7.30 at the sports centre, 40p for the hall.\n{me}',
        'Result: {dept} 4, {dept2} 2. {other} scored twice and has not stopped talking about it.\n{me}')),
    ('records', ('File {ref}', 'Missing file', 'Re: File {ref}'), (
        '{to},\nRecords say file {ref} was signed out to {dept} on the 12th and never came back. If it is '
        'on your desk under the tea mugs could you send it down. They are asking upstairs.\n{me}',
        'Found file {ref} -- it was in the wrong drawer in the long cabinet, filed under P for Pending. '
        'Sending it down with the 3 o\'clock post.\n{me}')),
    ('quiz', ('Quiz night', 'Quiz team', 'Thursday at {pub}'), (
        'Quiz at {pub} Thursday. We need someone who knows about sport, because {other} certainly does '
        'not. 20p each, winners get a gallon of bitter and their names on the board.\n{me}',
        'We came third. Lost it on the question about the capital of Upper Volta. {other} said '
        'Ouagadougou but nobody believed him.\n{me}')),
    ('rumour', ('Have you heard', 'Upstairs', 'Between ourselves'), (
        '{to},\nHave you heard they are moving all of {dept} to the fourth floor? {other} saw plans on '
        'Mr. Ashcroft\'s desk. Nobody I know has ever been to the fourth floor.\n'
        'Please delete this after reading.\n{me}',
        'Between ourselves, {other} was called up to Level 3 this morning and has not come back down. '
        'His coat is still on the stand. Probably nothing.\n{me}')),
    ('car', ('Lift home?', 'Car', 'Lift on Friday'), (
        '{to},\nCould you give me a lift on Friday? The car has failed its test -- the exhaust, and '
        'something about the sills. I can chip in for petrol, it is 79p a gallon now.\n{me}',
        'Your lights are on in Car Park D. The grey one with the dent, I think. {other} noticed when '
        'she went out for her break.\n{me}')),
    ('holiday', ('Holiday rota', 'Christmas leave', 'Leave sheet'), (
        '{to},\nThe Christmas leave sheet is on the board by the kettle. First come first served, and '
        'somebody from {dept} has to be in on the 27th. It will not be me this year.\n{me}',
        'Back from a week in {resort}. It rained five days out of seven but the caravan was dry. '
        'What have I missed? Do not say the {dept} audit.\n{me}')),
    ('tea', ('Tea money', 'Tea club', 'Milk'), (
        'Tea club money is due: 30p for the month. Also, whoever is using the milk and not putting it '
        'back in the fridge, please stop. It was cheese by Wednesday.\n{me}',
        '{to},\nThe kettle in the {floor} kitchen has died. {other} says she will bring her old one in '
        'tomorrow. Until then it is the machine or nothing.\n{me}')),
    ('typing', ('Your letters', 'Typing for {dept}', 'Re: Letters'), (
        '{to},\nYour {count} letters are typed and in the out tray. Please check the one to {firm} -- '
        'I could not read your writing on the second page. I put "regards" but it might be "regrets".\n'
        '{me}',
        'Can you send the {dept} tables down by three? We have {count} to get out before the post and '
        'Pauline is off with her back.\n{me}')),
    ('night', ('Thursday', 'Night out', 'Friday night'), (
        '{to},\nAre you still coming to the disco at {pub} on Friday? {other} has promised not to do '
        'the dance from last time. I am wearing the brown velvet.\n{me}',
        'I owe you a drink for covering for me on Tuesday. {pub} after work? Not a word to {other}.\n'
        '{me}')),
    ('noise', ('The noise', 'Noise from below', 'Basement'), (
        '{to},\nDoes anybody else hear the humming from under the floor in the afternoons? Estates say '
        'it is the heating. We do not have any heating.\n{me}',
        'They were taking crates down the service lift again last night. {other} counted forty. '
        'Estates say it is stationery. That is a lot of stationery.\n{me}')),
    ('memo', ('Re: Ashcroft memo', 'That memo', 'Re: ELECTRONIC MAIL'), (
        'Did you read Ashcroft\'s memo? "Personal messages may be deleted without notice." So mind what '
        'you put in these. Ring me instead -- {ext}.\n{me}',
        '{to},\nI have printed the memo and pinned it up, as instructed, next to the other memo about '
        'pinning up memos.\n{me}')),
    ('birthday', ('Cake', 'Birthday', '{other}\'s birthday'), (
        'It is {other}\'s birthday today. There is a cake in the {floor} kitchen. Come quickly before '
        '{dept} find out about it.\n{me}',
        '{to},\nThank you all for the card and the bottle. I am not opening it at my desk, before '
        'anyone asks.\n{me}')),
    ('overtime', ('Overtime', 'Saturday', 'Overtime sheets'), (
        '{to},\nOvertime sheets for October must be in to {dept} by Friday or they will not be paid '
        'until December. Time and a half Saturdays, double Sundays.\n{me}',
        'I can do Saturday morning but not the afternoon -- it is my sister\'s wedding in {town}. '
        'Is that any use?\n{me}')),
    ('terminal', ('My terminal', 'Screen gone funny', 'Help'), (
        '{to},\nMy screen has gone very bright and there is a line down the middle. {other} hit it and '
        'it got better and then worse. Should I ring the Systems Office?\n{me}',
        'Somebody has changed my password and I cannot get in. I am sending this from {other}\'s '
        'terminal. Please do not tell Systems.\n{me}')),
    ('shopping', ('Catalogue', 'The catalogue', 'Order'), (
        '{to},\nThe catalogue is in my drawer if you want to look. I am putting an order in Friday. '
        'The fondue set is 6.95 or 20 weeks at 35p.\n{me}',
        'Your order has come -- one Teasmade and the towels. It is under my desk. Heavy.\n{me}')),
    ('strike', ('Post', 'No post today', 'Re: Post'), (
        'No internal post again today -- the post room are having a meeting. This is why they gave us '
        'these things, I suppose.\n{me}',
        '{to},\nI sent the {dept} figures by the internal post on Monday and they have still not '
        'arrived. I am sending them by mail as well. Tell me if you get both.\n{me}')),
    ('sorry', ('Sorry', 'Yesterday', 'Apology'), (
        '{to},\nSorry about yesterday in the meeting. I did not mean it the way it came out. '
        'Coffee at {clock}?\n{me}',
        'I am sorry I shouted about the {dept} figures. It was not your fault. It was {other}\'s.\n'
        '{me}')),
    ('weekend', ('Weekend', 'Monday', 'How was it?'), (
        '{to},\nHow was the weekend? We went to {town} to see my mother and the car overheated on the '
        'way back. Spent two hours on the hard shoulder eating sandwiches.\n{me}',
        'Did you see the programme on Saturday about the people who live under the sea in a dome? '
        '{other} says it is going to be real one day.\n{me}')),
    ('plant', ('Your plant', 'The rubber plant', 'Plants'), (
        '{to},\nI have been watering your rubber plant while you were off. It has a new leaf. '
        '{other} says I am overwatering it.\n{me}',
        'Somebody has put a cigarette out in the yucca by the lifts again. Estates are going to take '
        'it away if it happens once more.\n{me}')),
    ('level', ('Level 4', 'Security pass', 'Pass'), (
        '{to},\nMy new pass came today. It is green, not blue like before. {other} has a red one. '
        'Nobody will tell me what the red ones open.\n{me}',
        'I took the wrong lift this morning and it went down instead of up. There is a floor below the '
        'car park. A man in a white coat sent me back up.\n{me}')),
)

#: Fill-ins for the scenes.
RESORTS = ('Bridlington', 'Tenby', 'Skegness', 'Newquay', 'Great Yarmouth', 'Ilfracombe', 'Rhyl', 'Whitby')
TOWNS = ('Leicester', 'Halifax', 'Swindon', 'Carlisle', 'Wolverhampton', 'Ipswich', 'Doncaster', 'Bath')
FIRMS = ('Pennant Brothers', 'Allwood & Lowe', 'the Northern Mutual', 'Castlegate Freight', 'Harrow Mills')
BABIES = ('Joanne', 'Lisa', 'Michelle', 'Claire', 'Darren', 'Lee', 'Stephen', 'Nicola', 'Gemma', 'Wayne')
FLOORS = ('the second floor', 'the third floor', 'the first floor', 'the mezzanine', 'B wing', 'C wing')


def _fill(text, rng, me, to, other):
    dept, dept2 = rng.sample(HOSTS, 2)
    values = {
        'me': me.first, 'to': to.first, 'other': other.first, 'pub': rng.choice(PUBS),
        'dish': rng.choice(DISHES), 'dept': dept.title(), 'dept2': dept2.title(),
        'clock': rng.choice(('ten to one', 'half twelve', 'five past', 'eleven', 'quarter past three')),
        'years': rng.choice(('twelve', 'nineteen', 'thirty-one', 'seven', 'twenty-two')),
        'pounds': '%d.%02d' % (rng.randint(9, 34), rng.choice((0, 15, 40, 55, 80))),
        'ext': str(rng.randint(2100, 4899)), 'ref': '%s/%d/%02d' % (rng.choice('ABCDKLMPRT'),
                                                                     rng.randint(100, 999), rng.randint(1, 78)),
        'floor': rng.choice(FLOORS), 'baby': rng.choice(BABIES), 'resort': rng.choice(RESORTS),
        'town': rng.choice(TOWNS), 'firm': rng.choice(FIRMS), 'count': rng.choice(('six', 'eleven', 'fourteen',
                                                                                  'twenty')),
    }
    return text.format(**values)


def personal(n):
    """The *n*-th personal message: ``{'from', 'to', 'cc', 'subject',
    'date', 'body', 'owner'}``, *owner* the Person whose terminal it is on
    (the addressee). The scene cycles through :data:`SCENES` (both of its
    bodies) before any comes round again, and everything else differs."""
    rng = _rng('personal', n)
    order = _rng('scene-order', n // (2 * len(SCENES))).sample(range(2 * len(SCENES)), 2 * len(SCENES))
    pick = order[n % (2 * len(SCENES))]
    scene = SCENES[pick // 2]
    body = scene[2][pick % 2]
    me = person(rng)
    to = person(rng, (me,))
    other = person(rng, (me, to))
    subject = _fill(rng.choice(scene[1]), rng, me, to, other)
    if rng.random() < 0.25 and not subject.startswith('Re:'):
        subject = 'Re: ' + subject
    _, date = _date(rng)
    cc = ''
    if rng.random() < 0.3:
        cc = person(rng, (me, to, other)).address
    return {'from': me.address, 'to': to.address, 'cc': cc, 'subject': subject, 'date': date,
            'body': _fill(body, rng, me, to, other), 'owner': to}


# --- the screens -------------------------------------------------------------------------

def _wrap(text, width=WIDTH):
    lines = []
    for para in text.split('\n'):
        indent = len(para) - len(para.lstrip(' '))
        if para.strip()[:2].rstrip('.').isdigit() or para.lstrip().startswith(('1.', '2.', '3.', '4.', '5.')):
            sub = ' ' * (indent + 3)
        else:
            sub = ''
        lines += textwrap.wrap(para, width, subsequent_indent=sub) or ['']
    return lines


def _bar(left, right):
    space = COLUMNS - len(left) - len(right) - 2
    return (' ' + left + ' ' * max(1, space) + right + ' ')[:COLUMNS]


def message_screen(msg, number, total, owner_user):
    """``(title, lines, command)``: a message as the mail program shows it."""
    title = _bar('%s V2.3   %s' % (SYSTEM, COMPANY), 'MESSAGE %d OF %d   %s' % (number, total, owner_user))
    head = ['Date:    ' + msg['date'],
            'From:    ' + msg['from'],
            'To:      ' + msg['to']]
    if msg.get('cc'):
        head.append('cc:      ' + msg['cc'])
    head.append('Subject: ' + msg['subject'])
    body = _wrap(msg['body'])
    room = ROWS - 4 - len(head) - 1
    if len(body) > room:
        body = body[:room - 1] + ['-- MORE --']
    lines = head + ['-' * WIDTH] + body
    return title, lines, ' N=NEXT  P=PREV  R=REPLY  F=FORWARD  D=DELETE  H=HARDCOPY  Q=QUIT'


def listing_screen(rng, owner, n):
    """A mailbox listing: its owner's own messages, newest last."""
    rows = []
    count = rng.randint(9, 15)
    for k in range(count):
        if k == 2:
            frm, subject = 'R.W.ASHCROFT', CORPORATE['subject']
        elif rng.random() < 0.18:
            j = JUNK[rng.randrange(len(JUNK))]
            frm, subject = j[0].split(' at ')[0], j[1]
        else:
            m = personal(1000003 + n * 31 + k)
            frm, subject = m['from'].split(' at ')[0], m['subject']
        day = WEEKDAYS[min(3, k * 4 // count)][1]
        flag = 'N' if k >= count - rng.randint(1, 4) else ' '
        rows.append(('%s %3d  %2d-OCT  %-16s %s' % (flag, k + 1, day, frm[:16], subject))[:WIDTH])
    title = _bar('%s V2.3   %s' % (SYSTEM, COMPANY), 'MAILBOX %s   %d MESSAGES' % (owner.user, count))
    lines = ['  #  DATE    FROM             SUBJECT', '-' * WIDTH] + rows[-(ROWS - 6):]
    return title, lines, ' TYPE A MESSAGE NUMBER, OR  S=SEND  Q=QUIT'


def draft_screen(msg):
    """A reply half typed: the cursor at the end of it."""
    title = _bar('%s V2.3   %s' % (SYSTEM, COMPANY), 'COMPOSE')
    head = ['To:      ' + msg['from'], 'Subject: Re: ' + msg['subject'].replace('Re: ', '')]
    words = _wrap(msg['reply'])
    lines = head + ['-' * WIDTH] + words
    return title, lines, ' END WITH A LINE CONTAINING ONLY "."   CTRL-C TO ABANDON'


def signon_screen(rng):
    title = _bar('%s CENTRAL SYSTEM' % COMPANY, 'PORT %02d' % rng.randint(1, 96))
    lines = ['', '%s TIME SHARING SERVICE    26-OCT-78  %s' % (COMPANY, _time(rng)), '',
             'THIS TERMINAL IS FOR THE USE OF AUTHORISED STAFF ONLY.',
             'ALL SESSIONS ARE RECORDED.', '',
             'USER NAME:  ', 'PASSWORD:   ']
    return title, lines, ' PRESS RETURN AFTER EACH ENTRY'


#: Reply openings for drafts (the person at the terminal is halfway through).
REPLIES = ('Thanks -- yes, count me in. I will bring the', 'No, I have not seen it. Have you asked',
           'I would rather not put that in writing. Ring me on', 'Yes please. Could you also get me a',
           'Sorry, I cannot do Thursday, it is my', 'Was it you who left the', 'Ha! I wondered who it was. '
           'Tell him from me that')


#: What share of terminals shows what: of every 20, this many.
MIX = (('corporate', 4), ('personal', 11), ('junk', 2), ('listing', 1), ('draft', 1), ('signon', 1))


def kind_of(index):
    """What the terminal *index* shows."""
    slots = [kind for kind, count in MIX for _ in range(count)]
    order = _rng('mix', index // len(slots)).sample(slots, len(slots))
    return order[index % len(slots)]


def _personal_number(index):
    """Terminals showing personal mail are numbered on, so each has its own."""
    slots = [kind for kind, count in MIX for _ in range(count)]
    block = index // len(slots)
    order = _rng('mix', block).sample(slots, len(slots))
    before = order[:index % len(slots)].count('personal')
    per_block = sum(count for kind, count in MIX if kind == 'personal')
    return block * per_block + before


def terminal_screen(index):
    """``(kind, title, lines, command)`` for the terminal *index*."""
    kind = kind_of(index)
    rng = _rng('terminal', index)
    owner = person(rng)
    total = rng.randint(4, 19)
    number = rng.randint(1, total)
    if kind == 'corporate':
        msg = dict(CORPORATE)
        return (kind,) + message_screen(msg, number, total, owner.user)
    if kind == 'junk':
        frm, subject, body = JUNK[rng.randrange(len(JUNK))]
        msg = {'from': frm, 'to': owner.address, 'subject': subject, 'body': body,
               'date': _date(rng)[1]}
        return (kind,) + message_screen(msg, number, total, owner.user)
    if kind == 'personal':
        msg = personal(_personal_number(index))
        return (kind,) + message_screen(msg, number, total, msg['owner'].user)
    if kind == 'listing':
        return (kind,) + listing_screen(rng, owner, index)
    if kind == 'draft':
        msg = personal(500009 + index)
        msg['reply'] = '%s,\n%s' % (_first_of(msg), rng.choice(REPLIES))
        return (kind,) + draft_screen(msg)
    return (kind,) + signon_screen(rng)


def _first_of(msg):
    return msg['from'].split(' at ')[0].split('.', 1)[1].title()


# --- the GUI ---------------------------------------------------------------------------

def _text(name, row, text, rows=1, inverse=False, animation='none'):
    from engine import gui_surface as gs
    x = MARGIN * CHAR_W - (CHAR_W if inverse else 0)
    w = WIDTH * CHAR_W + (2 * CHAR_W if inverse else 0)
    return gs.new_element('text', name, [x, row * CHAR_H, w, rows * CHAR_H], text=text, align='left',
                          inverse=inverse, animation=animation, anim_speed=1.6 if animation == 'blink' else 60.0)


def layout(index):
    """The terminal *index*'s GUI layout (engine.gui_surface), in the
    terminal style, green phosphor, 80 columns."""
    from engine import gui_surface as gs
    kind, title, lines, command = terminal_screen(index)
    out = gs.new_layout(list(CANVAS))
    out.update(style='terminal', phosphor='green', columns=COLUMNS, bezel=False, cursor=False)
    elements = [_text('Title', 0, title[MARGIN - 1:COLUMNS - MARGIN + 1], inverse=True)]
    body = lines[:ROWS - 4]
    elements.append(_text('Page', 2, '\n'.join(body), rows=len(body) or 1))
    elements.append(_text('Commands', ROWS - 2, command[:WIDTH + 2], inverse=True))
    prompt = {'signon': '', 'draft': ''}.get(kind, 'MAIL> ')
    if kind == 'signon':
        row = 2 + len(body) - 2
        elements.append(_text('Cursor', row, ' ' * 12 + '_', animation='blink'))
    elif kind == 'draft':
        last = body[-1] if body else ''
        elements.append(_text('Cursor', 2 + len(body) - 1, ' ' * min(len(last) + 1, WIDTH - 1) + '_',
                              animation='blink'))
    else:
        elements.append(_text('Prompt', ROWS - 1, prompt))
        elements.append(_text('Cursor', ROWS - 1, ' ' * len(prompt) + '_', animation='blink'))
    out['elements'] = elements
    return out


def terminal_props(index):
    """Prop properties for a Terminal_70s showing the screen *index*."""
    return {'gui_faces': {SCREEN_MATERIAL: layout(index)}}


if __name__ == '__main__':
    count = int(sys.argv[1]) if len(sys.argv) > 1 else 8
    for i in range(count):
        kind, title, lines, command = terminal_screen(i)
        print('=' * COLUMNS)
        print(title)
        print()
        for line in lines:
            print(' ' * MARGIN + line)
        print(command)
        print('[%d: %s]' % (i, kind))
